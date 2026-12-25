//! Level file reader: XML → scoped, evaluated elements → typed [`Level`].
//! Port of Drivey.js `buildLevel.js` + `levelSchemas.js` +
//! `parseFunctions.js`.
//!
//! Pass one (`simplify`) walks the document with a scope of named values,
//! evaluates `{expressions}`, hoists `<number>`, `<repeat>` and `<road>`
//! ids into the scope, instantiates `<repeat>` bodies and splices them into
//! their parent.  Pass two reads typed attributes with per-tag defaults.

use std::collections::HashMap;

use glam::DVec2;

use super::expr::{self, Scope, Value};
use super::{
    Cityscape, Clouds, Feature, Item, Level, LevelError, Line, LineKind, MAIN_ROAD, Part, PartKind,
    Shape,
};
use crate::road::RoadSpec;

/// An attribute after scope evaluation.
#[derive(Debug, Clone, PartialEq)]
enum Attr {
    /// From a numeric `{expression}`.
    Num(f64),
    /// Written literally; parsed per attribute when read.
    Text(String),
    /// From an `{identifier}` naming a road.
    Road(String),
}

/// An element with evaluated attributes and spliced children.
#[derive(Debug, Clone, PartialEq)]
struct Element {
    tag: String,
    attrs: Vec<(String, Attr)>,
    children: Vec<Element>,
}

/// JavaScript `parseFloat`: the longest numeric prefix, NaN if none.
fn js_parse_float(s: &str) -> f64 {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        return if bytes[0] == b'-' {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - digits_start;
    let mut frac_digits = 0;
    if i < bytes.len() && bytes[i] == b'.' {
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        frac_digits = j - i - 1;
        if int_digits > 0 || frac_digits > 0 {
            i = j;
        }
    }
    if int_digits == 0 && frac_digits == 0 {
        return f64::NAN;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        if j < bytes.len() && bytes[j].is_ascii_digit() {
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    s[..i].parse().unwrap_or(f64::NAN)
}

/// `safeParseFloat`: NaN becomes 0.
fn safe_parse_float(s: &str) -> f64 {
    let f = js_parse_float(s);
    if f.is_nan() { 0.0 } else { f }
}

/// `safeParseInt`: JavaScript `parseInt`, NaN becomes 0.
fn safe_parse_int(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let n: i64 = digits.parse().unwrap_or(0);
    if neg { -n } else { n }
}

fn parse_number_list(s: &str) -> Vec<f64> {
    s.split(',').map(|x| safe_parse_float(x.trim())).collect()
}

impl Element {
    fn attr(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, a)| a)
    }

    fn road_where_number(&self, name: &str) -> LevelError {
        LevelError::RoadWhereNumber {
            tag: self.tag.clone(),
            attr: name.to_string(),
        }
    }

    /// A float attribute; `None` when absent.
    fn opt_f64(&self, name: &str) -> Result<Option<f64>, LevelError> {
        match self.attr(name) {
            None => Ok(None),
            Some(Attr::Num(n)) => Ok(Some(*n)),
            Some(Attr::Text(s)) => Ok(Some(safe_parse_float(s))),
            Some(Attr::Road(_)) => Err(self.road_where_number(name)),
        }
    }

    fn f64(&self, name: &str, default: f64) -> Result<f64, LevelError> {
        Ok(self.opt_f64(name)?.unwrap_or(default))
    }

    fn opt_int(&self, name: &str) -> Result<Option<i64>, LevelError> {
        match self.attr(name) {
            None => Ok(None),
            Some(Attr::Num(n)) => Ok(Some(n.trunc() as i64)),
            Some(Attr::Text(s)) => Ok(Some(safe_parse_int(s))),
            Some(Attr::Road(_)) => Err(self.road_where_number(name)),
        }
    }

    fn int(&self, name: &str, default: i64) -> Result<i64, LevelError> {
        Ok(self.opt_int(name)?.unwrap_or(default))
    }

    /// `parseBool`: literally `"true"`.
    fn bool(&self, name: &str) -> bool {
        matches!(self.attr(name), Some(Attr::Text(s)) if s == "true")
    }

    fn list(&self, name: &str) -> Result<Option<Vec<f64>>, LevelError> {
        match self.attr(name) {
            None => Ok(None),
            Some(Attr::Num(n)) => Ok(Some(vec![*n])),
            Some(Attr::Text(s)) => Ok(Some(parse_number_list(s))),
            Some(Attr::Road(_)) => Err(self.road_where_number(name)),
        }
    }

    /// `parseVec2`: `new Vector2(...list)`, a missing y is 0.
    fn vec2(&self, name: &str, default: DVec2) -> Result<DVec2, LevelError> {
        Ok(match self.list(name)? {
            None => default,
            Some(l) => DVec2::new(
                l.first().copied().unwrap_or(0.0),
                l.get(1).copied().unwrap_or(0.0),
            ),
        })
    }

    /// `parseColor`: `new Color(r, g, b)`; a missing component is 0.
    fn color(&self, name: &str, default: [f64; 3]) -> Result<[f64; 3], LevelError> {
        Ok(match self.list(name)? {
            None => default,
            Some(l) => [
                l.first().copied().unwrap_or(0.0),
                l.get(1).copied().unwrap_or(0.0),
                l.get(2).copied().unwrap_or(0.0),
            ],
        })
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.attr(name) {
            Some(Attr::Text(s)) => Some(s),
            _ => None,
        }
    }

    /// A road reference; absent means the main road.
    fn road(&self, name: &str) -> Result<String, LevelError> {
        match self.attr(name) {
            None => Ok(MAIN_ROAD.to_string()),
            Some(Attr::Road(id)) => Ok(id.clone()),
            Some(Attr::Num(n)) => Err(LevelError::NotARoad {
                tag: self.tag.clone(),
                attr: name.to_string(),
                value: n.to_string(),
            }),
            Some(Attr::Text(s)) => Err(LevelError::NotARoad {
                tag: self.tag.clone(),
                attr: name.to_string(),
                value: s.clone(),
            }),
        }
    }

    fn road_spec(&self) -> Result<RoadSpec, LevelError> {
        let basis = match self.attr("basis") {
            None => None,
            Some(_) => Some(self.road("basis")?),
        };
        Ok(RoadSpec {
            basis,
            windiness: self.f64("windiness", 0.0)?,
            scale: self.vec2("scale", DVec2::ONE)?,
            seed: self.opt_int("seed")?.map(|s| s as u32),
            spline_points: self.list("spline-points")?.unwrap_or_default(),
            length: self.f64("length", 1000.0)?,
        })
    }
}

/// `rowSpacing` → `row-spacing`, so camelCase attributes also work.
fn dashify(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn evaluate_attr(tag: &str, name: &str, raw: &str, scope: &Scope) -> Result<Attr, LevelError> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        return match expr::eval(inner, scope) {
            Ok(Value::Number(n)) => Ok(Attr::Num(n)),
            Ok(Value::Road(id)) => Ok(Attr::Road(id)),
            Err(source) => Err(LevelError::Expr {
                tag: tag.to_string(),
                attr: name.to_string(),
                value: raw.to_string(),
                source,
            }),
        };
    }
    Ok(Attr::Text(raw.to_string()))
}

/// Pass one.  `scope` is the scope the element lives in (hoists go there);
/// children get a copy.
fn simplify(
    node: roxmltree::Node,
    scope: &mut Scope,
    roads: &mut HashMap<String, RoadSpec>,
) -> Result<Element, LevelError> {
    let tag = node.tag_name().name().to_ascii_lowercase();
    // An empty value means "absent" (Drivey.js returns undefined for "").
    let attrs = node
        .attributes()
        .filter(|a| !a.value().is_empty())
        .map(|a| {
            let name = dashify(a.name());
            let value = evaluate_attr(&tag, &name, a.value(), scope)?;
            Ok((name, value))
        })
        .collect::<Result<Vec<_>, LevelError>>()?;
    let mut element = Element {
        tag,
        attrs,
        children: Vec::new(),
    };

    let id = element.text("id").map(str::to_string);
    let mut repeat: Option<(String, i64)> = None;
    match element.tag.as_str() {
        "number" => {
            let value = element.f64("value", 0.0)?;
            if let Some(id) = &id {
                scope.insert(id.clone(), Value::Number(value));
            }
        }
        "repeat" => {
            let count = element.int("value", 1)?;
            if let Some(id) = &id {
                scope.insert(id.clone(), Value::Number(count as f64));
            }
            repeat = Some((id.clone().unwrap_or_default(), count));
        }
        "road" | "drivey" => {
            let id = if element.tag == "drivey" {
                MAIN_ROAD.to_string()
            } else {
                id.clone().unwrap_or_default()
            };
            roads.insert(id.clone(), element.road_spec()?);
            scope.insert(id.clone(), Value::Road(id));
        }
        _ => {}
    }

    let iterations = repeat.as_ref().map_or(1, |(_, n)| (*n).max(0));
    for index in 0..iterations {
        let mut child_scope = scope.clone();
        if let Some((iter_id, _)) = &repeat {
            child_scope.insert(iter_id.clone(), Value::Number(index as f64));
        }
        for child in node.children().filter(roxmltree::Node::is_element) {
            let child = simplify(child, &mut child_scope, roads)?;
            if child.tag == "repeat" {
                element.children.extend(child.children);
            } else {
                element.children.push(child);
            }
        }
    }
    Ok(element)
}

/// Read a level file.
pub(super) fn parse(text: &str) -> Result<Level, LevelError> {
    let doc = roxmltree::Document::parse(text)?;
    let root = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("drivey"))
        .ok_or(LevelError::NoDriveyElement)?;
    let mut scope = Scope::new();
    let mut roads = HashMap::new();
    let root = simplify(root, &mut scope, &mut roads)?;
    build_level(&root, roads)
}

fn build_level(root: &Element, roads: HashMap<String, RoadSpec>) -> Result<Level, LevelError> {
    let mut items = Vec::new();
    for child in &root.children {
        match child.tag.as_str() {
            "shape" => items.push(Item::Shape(shape(child)?)),
            "feature" => items.push(Item::Feature(feature(child)?)),
            "cityscape" => items.push(Item::Cityscape(cityscape(child)?)),
            "clouds" => items.push(Item::Clouds(clouds(child)?)),
            "number" | "road" => {}
            other => tracing::warn!(tag = other, "unknown level element, ignored"),
        }
    }
    Ok(Level {
        name: root.text("name").unwrap_or("Untitled Level").to_string(),
        tint: root.color("tint", [0.7, 0.7, 0.7])?,
        sky_high: root.f64("sky-high", 0.0)?,
        sky_low: root.f64("sky-low", 0.0)?,
        ground: root.f64("ground", 0.0)?,
        cruise_speed: root.f64("cruise-speed", 50.0 / 3.0)?,
        lane_width: root.f64("lane-width", 2.0)?,
        num_lanes: root.f64("num-lanes", 1.0)?,
        spin: root.f64("spin", 0.0)?,
        traffic: root.text("traffic") != Some("false"),
        cockpit: root.text("cockpit") == Some("true"),
        profile: root
            .list("profile")?
            .unwrap_or_default()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| [c[0], c[1].round(), c[2]])
            .collect(),
        roads,
        items,
    })
}

fn shape(e: &Element) -> Result<Shape, LevelError> {
    let mut lines = Vec::new();
    for child in &e.children {
        let kind = match child.tag.as_str() {
            "solid" => LineKind::Solid,
            "dashed" => LineKind::Dashed,
            "dotted" => LineKind::Dotted,
            "number" | "repeat" | "road" => continue,
            other => {
                tracing::warn!(tag = other, "unknown <shape> child, ignored");
                continue;
            }
        };
        lines.push(Line {
            kind,
            road: child.road("road")?,
            mirror: child.bool("mirror"),
            x: child.f64("x", 0.0)?,
            width: child.f64("width", 1.0)?,
            start: child.opt_f64("start")?,
            end: child.opt_f64("end")?,
            spacing: child.f64("spacing", if kind == LineKind::Solid { 0.0 } else { 1.0 })?,
            length: child.f64("length", 1.0)?,
        });
    }
    Ok(Shape {
        id: e.text("id").map(str::to_string),
        shade: e.f64("shade", 0.5)?,
        alpha: e.f64("alpha", 1.0)?,
        fade: e.f64("fade", 0.0)?,
        y: e.f64("y", 0.0)?,
        height: e.f64("height", 0.0)?,
        scale: e.vec2("scale", DVec2::ONE)?,
        lines,
    })
}

fn feature(e: &Element) -> Result<Feature, LevelError> {
    let mut parts = Vec::new();
    for child in &e.children {
        let kind = match child.tag.as_str() {
            "box" => PartKind::Box,
            "disk" => PartKind::Disk,
            "wire" => PartKind::Wire,
            "star" => PartKind::Star,
            "big_star" => PartKind::BigStar,
            "neutron_star" => PartKind::NeutronStar,
            "number" | "repeat" | "road" => continue,
            other => {
                tracing::warn!(tag = other, "unknown <feature> child, ignored");
                continue;
            }
        };
        parts.push(Part {
            kind,
            shade: child.f64("shade", 0.5)?,
            alpha: child.f64("alpha", 1.0)?,
            fade: child.f64("fade", 0.0)?,
            mirror: child.bool("mirror"),
            x: child.f64("x", 0.0)?,
            width: child.f64("width", 1.0)?,
            y: child.f64("y", 0.0)?,
            height: child.f64("height", 0.0)?,
            z: child.f64("z", 0.0)?,
            length: child.f64("length", 0.0)?,
            angle: child.f64("angle", 0.0)?,
        });
    }
    Ok(Feature {
        id: e.text("id").map(str::to_string),
        spacing: e.f64("spacing", 1.0)?,
        road: e.road("road")?,
        start: e.opt_f64("start")?,
        end: e.opt_f64("end")?,
        avoid: e
            .text("avoid")
            .map(|ids| {
                ids.split([',', ' '])
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        parts,
    })
}

fn cityscape(e: &Element) -> Result<Cityscape, LevelError> {
    Ok(Cityscape {
        road: e.road("road")?,
        row_spacing: e.f64("row-spacing", 200.0)?,
        column_spacing: e.f64("column-spacing", 200.0)?,
        heights: e.list("heights")?.unwrap_or_else(|| vec![50.0]),
        width: e.f64("width", 100.0)?,
        proximity: e.f64("proximity", 100.0)?,
        radius: e.f64("radius", 2000.0)?,
        shade: e.f64("shade", 0.5)?,
    })
}

fn clouds(e: &Element) -> Result<Clouds, LevelError> {
    Ok(Clouds {
        count: e.int("count", 100)?,
        shade: e.f64("shade", 0.5)?,
        scale: e.vec2("scale", DVec2::new(1000.0, 1000.0))?,
        altitude: e.f64("altitude", 0.0)?,
        cloud_radius: e.f64("cloud-radius", 50.0)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javascript_number_parsing() {
        assert_eq!(js_parse_float("3.5abc"), 3.5);
        assert_eq!(js_parse_float(" -2"), -2.0);
        assert_eq!(js_parse_float(".5"), 0.5);
        assert_eq!(js_parse_float("1e3"), 1000.0);
        assert_eq!(js_parse_float("1e"), 1.0);
        assert!(js_parse_float("abc").is_nan());
        assert!(js_parse_float("").is_nan());
        assert_eq!(safe_parse_float("x"), 0.0);
        assert_eq!(safe_parse_int("42.9"), 42);
        assert_eq!(safe_parse_int("-7x"), -7);
        assert_eq!(safe_parse_int("x"), 0);
        assert_eq!(parse_number_list("1, 0.5, 0.1"), vec![1.0, 0.5, 0.1]);
    }

    #[test]
    fn deep_dark_night_parses() {
        let text = include_str!("../../../../levels/DeepDarkNight.html");
        let level = Level::parse(text).unwrap();
        assert_eq!(level.name, "The Deep Dark Night");
        assert_eq!(level.lane_width, 3.0);
        assert_eq!(level.main_road().windiness, 0.3);
        assert_eq!(level.main_road().length, 7000.0);
        assert_eq!(level.tint, [0.7, 0.7, 0.7]);
        assert_eq!(level.spin, 0.0);
        assert!(level.traffic);
        assert!(level.profile.is_empty());
        let hilly = Level::parse(r#"<drivey profile="5, 2, 0, 1, 3.2, 1.5"></drivey>"#).unwrap();
        assert_eq!(hilly.profile, vec![[5.0, 2.0, 0.0], [1.0, 3.0, 1.5]]);
        assert!(
            (hilly.elevation(0.125) - (5.0 + (std::f64::consts::TAU * 3.0 * 0.125 + 1.5).sin()))
                .abs()
                < 1e-9
        );
        assert!(
            (hilly.elevation(0.0) - hilly.elevation(1.0)).abs() < 1e-9,
            "closed loop"
        );
        assert!(
            (hilly.slope(0.0, 1000.0)
                - (5.0 * std::f64::consts::TAU * 2.0 + 3.0 * std::f64::consts::TAU * 1.5f64.cos())
                    / 1000.0)
                .abs()
                < 1e-9
        );
        assert_eq!(level.items.len(), 2);
        let Item::Shape(shape) = &level.items[0] else {
            panic!("{:?}", level.items[0]);
        };
        assert_eq!(shape.shade, 0.75);
        assert_eq!(shape.fade, 5.0);
        assert_eq!(shape.lines.len(), 2);
        assert_eq!(shape.lines[0].kind, LineKind::Dashed);
        assert_eq!(shape.lines[0].width, 0.2);
        assert_eq!(shape.lines[0].length, 4.0);
        assert_eq!(shape.lines[0].spacing, 10.0);
        assert!(shape.lines[1].mirror);
        assert_eq!(shape.lines[1].x, 3.0);
        let Item::Feature(posts) = &level.items[1] else {
            panic!("{:?}", level.items[1]);
        };
        assert_eq!(posts.spacing, 50.0);
        assert_eq!(posts.parts.len(), 1);
        assert_eq!(posts.parts[0].kind, PartKind::Box);
        assert_eq!(posts.parts[0].shade, 0.75);
        assert_eq!(posts.parts[0].height, 0.6);
        assert!(posts.parts[0].mirror);
    }

    #[test]
    fn repeat_splices_and_scopes() {
        let text = r#"<drivey length="100">
            <number id="w" value="2"></number>
            <repeat id="i" value="3">
              <number id="h" value="{i * w}"></number>
              <shape height="{h}"><solid x="{i - 1}"></solid></shape>
            </repeat>
            <shape height="{w}"></shape>
          </drivey>"#;
        let level = Level::parse(text).unwrap();
        let heights: Vec<f64> = level
            .items
            .iter()
            .map(|i| match i {
                Item::Shape(s) => s.height,
                _ => panic!(),
            })
            .collect();
        assert_eq!(heights, vec![0.0, 2.0, 4.0, 2.0]);
        let Item::Shape(s) = &level.items[2] else {
            panic!()
        };
        assert_eq!(s.lines[0].x, 1.0);
        // `h` was hoisted into the repeat body's scope, not the root's.
        assert!(matches!(
            Level::parse(
                r#"<drivey><repeat id="i" value="1"><number id="h" value="1"></number></repeat><shape height="{h}"></shape></drivey>"#
            ),
            Err(LevelError::Expr { .. })
        ));
    }

    #[test]
    fn roads_and_basis() {
        let text = r#"<drivey length="100" windiness="0.2">
            <road id="wide" basis="{mainRoad}" scale="2, 1"></road>
            <shape><solid road="{wide}"></solid><solid></solid></shape>
          </drivey>"#;
        let level = Level::parse(text).unwrap();
        assert_eq!(level.roads["wide"].basis.as_deref(), Some("mainRoad"));
        assert_eq!(level.roads["wide"].scale, DVec2::new(2.0, 1.0));
        let Item::Shape(s) = &level.items[0] else {
            panic!()
        };
        assert_eq!(s.lines[0].road, "wide");
        assert_eq!(s.lines[1].road, "mainRoad");
        assert!(matches!(
            Level::parse(r#"<drivey><shape><solid road="7"></solid></shape></drivey>"#),
            Err(LevelError::NotARoad { .. })
        ));
        assert!(matches!(
            Level::parse(r#"<drivey><shape shade="{mainRoad}"></shape></drivey>"#),
            Err(LevelError::RoadWhereNumber { .. })
        ));
        assert!(matches!(
            Level::parse("<html></html>"),
            Err(LevelError::NoDriveyElement)
        ));
        assert!(matches!(Level::parse("<drivey"), Err(LevelError::Xml(_))));
    }
}
