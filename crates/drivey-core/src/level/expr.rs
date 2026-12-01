//! The `{expression}` language of level attributes: arithmetic over
//! numbers and named values, a few functions, and bare identifiers that
//! name roads.  Replaces `expr-eval` in Drivey.js; the levels use
//! `+ - * /`, parentheses, `sin`, `cos` and `PI`.

use std::collections::HashMap;
use std::f64::consts::{E, PI};

use thiserror::Error;

/// A value in scope: a number (from `<number>`, `<repeat>` indices) or a
/// road, by id.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A number.
    Number(f64),
    /// A road reference (its id).
    Road(String),
}

/// Names visible to an expression.
pub type Scope = HashMap<String, Value>;

/// Why an expression did not evaluate.
#[derive(Debug, Error, Clone, PartialEq)]
#[non_exhaustive]
pub enum ExprError {
    /// A character that is not part of the language.
    #[error("unexpected character {0:?} at offset {1}")]
    UnexpectedChar(char, usize),
    /// The expression stopped early.
    #[error("unexpected end of expression")]
    UnexpectedEnd,
    /// A token that does not fit here.
    #[error("unexpected {0}")]
    UnexpectedToken(String),
    /// A name not in scope.
    #[error("unknown identifier {0:?}")]
    UnknownIdentifier(String),
    /// A call to a function this evaluator does not have.
    #[error("unknown function {0:?}")]
    UnknownFunction(String),
    /// A function called with the wrong number of arguments.
    #[error("{0}() takes {1} argument(s)")]
    Arity(String, usize),
    /// A road used in arithmetic.
    #[error("{0:?} is a road, not a number")]
    RoadInArithmetic(String),
}

/// Evaluate `expr` (without its braces) against `scope`.  A bare
/// identifier naming a road yields [`Value::Road`]; anything else must be
/// numeric.
pub fn eval(expr: &str, scope: &Scope) -> Result<Value, ExprError> {
    let trimmed = expr.trim();
    if is_identifier(trimmed)
        && let Some(Value::Road(id)) = scope.get(trimmed)
    {
        return Ok(Value::Road(id.clone()));
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        scope,
    };
    let value = parser.expr()?;
    if let Some(token) = parser.tokens.get(parser.pos) {
        return Err(ExprError::UnexpectedToken(token.describe()));
    }
    Ok(Value::Number(value))
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Ident(String),
    Op(char),
}

impl Token {
    fn describe(&self) -> String {
        match self {
            Token::Num(n) => format!("number {n}"),
            Token::Ident(s) => format!("identifier {s:?}"),
            Token::Op(c) => format!("{c:?}"),
        }
    }
}

fn tokenize(s: &str) -> Result<Vec<Token>, ExprError> {
    let mut tokens = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let mut j = i + 1;
                if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j].is_ascii_digit() {
                    i = j;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text = &s[start..i];
            let n: f64 = text
                .parse()
                .map_err(|_| ExprError::UnexpectedToken(format!("number {text:?}")))?;
            tokens.push(Token::Num(n));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            tokens.push(Token::Ident(s[start..i].to_string()));
        } else if "+-*/^(),".contains(c) {
            tokens.push(Token::Op(c));
            i += 1;
        } else {
            return Err(ExprError::UnexpectedChar(c, i));
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    pos: usize,
    scope: &'a Scope,
}

impl Parser<'_> {
    fn peek_op(&self) -> Option<char> {
        match self.tokens.get(self.pos) {
            Some(Token::Op(c)) => Some(*c),
            _ => None,
        }
    }

    fn take_op(&mut self, c: char) -> bool {
        if self.peek_op() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Result<f64, ExprError> {
        let mut v = self.term()?;
        loop {
            if self.take_op('+') {
                v += self.term()?;
            } else if self.take_op('-') {
                v -= self.term()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn term(&mut self) -> Result<f64, ExprError> {
        let mut v = self.unary()?;
        loop {
            if self.take_op('*') {
                v *= self.unary()?;
            } else if self.take_op('/') {
                v /= self.unary()?;
            } else {
                return Ok(v);
            }
        }
    }

    fn unary(&mut self) -> Result<f64, ExprError> {
        if self.take_op('-') {
            return Ok(-self.unary()?);
        }
        if self.take_op('+') {
            return self.unary();
        }
        let base = self.primary()?;
        if self.take_op('^') {
            let exponent = self.unary()?;
            return Ok(base.powf(exponent));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<f64, ExprError> {
        let token = self
            .tokens
            .get(self.pos)
            .cloned()
            .ok_or(ExprError::UnexpectedEnd)?;
        self.pos += 1;
        match token {
            Token::Num(n) => Ok(n),
            Token::Op('(') => {
                let v = self.expr()?;
                if !self.take_op(')') {
                    return Err(match self.tokens.get(self.pos) {
                        Some(t) => ExprError::UnexpectedToken(t.describe()),
                        None => ExprError::UnexpectedEnd,
                    });
                }
                Ok(v)
            }
            Token::Ident(name) => {
                if self.take_op('(') {
                    let mut args = Vec::new();
                    if !self.take_op(')') {
                        loop {
                            args.push(self.expr()?);
                            if self.take_op(')') {
                                break;
                            }
                            if !self.take_op(',') {
                                return Err(match self.tokens.get(self.pos) {
                                    Some(t) => ExprError::UnexpectedToken(t.describe()),
                                    None => ExprError::UnexpectedEnd,
                                });
                            }
                        }
                    }
                    return call(&name, &args);
                }
                match name.as_str() {
                    "PI" => Ok(PI),
                    "E" => Ok(E),
                    _ => match self.scope.get(&name) {
                        Some(Value::Number(n)) => Ok(*n),
                        Some(Value::Road(_)) => Err(ExprError::RoadInArithmetic(name)),
                        None => Err(ExprError::UnknownIdentifier(name)),
                    },
                }
            }
            other => Err(ExprError::UnexpectedToken(other.describe())),
        }
    }
}

fn call(name: &str, args: &[f64]) -> Result<f64, ExprError> {
    let one = |f: fn(f64) -> f64| -> Result<f64, ExprError> {
        match args {
            [x] => Ok(f(*x)),
            _ => Err(ExprError::Arity(name.to_string(), 1)),
        }
    };
    match name {
        "sin" => one(f64::sin),
        "cos" => one(f64::cos),
        "tan" => one(f64::tan),
        "asin" => one(f64::asin),
        "acos" => one(f64::acos),
        "atan" => one(f64::atan),
        "sqrt" => one(f64::sqrt),
        "abs" => one(f64::abs),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "round" => one(f64::round),
        "exp" => one(f64::exp),
        "log" | "ln" => one(f64::ln),
        "fract" => one(crate::math::fract),
        // A deterministic hash in 0..1 (the shader's `rand`), for levels
        // that want variety without a seed: `rand(i)`, `rand(i + 0.5)`.
        "rand" => one(|x| crate::math::fract((x * 12.9898).sin() * 43758.5453)),
        "atan2" => match args {
            [y, x] => Ok(y.atan2(*x)),
            _ => Err(ExprError::Arity(name.to_string(), 2)),
        },
        "min" if !args.is_empty() => Ok(args.iter().copied().fold(f64::INFINITY, f64::min)),
        "max" if !args.is_empty() => Ok(args.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        _ => Err(ExprError::UnknownFunction(name.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> Scope {
        let mut s = Scope::new();
        s.insert("i".into(), Value::Number(3.0));
        s.insert("poleHeight".into(), Value::Number(6.0));
        s.insert("lampHeight".into(), Value::Number(0.5));
        s.insert("mainRoad".into(), Value::Road("mainRoad".into()));
        s
    }

    fn num(e: &str) -> f64 {
        match eval(e, &scope()) {
            Ok(Value::Number(n)) => n,
            other => panic!("{e}: {other:?}"),
        }
    }

    #[test]
    fn the_expressions_the_levels_use() {
        assert_eq!(num("i - 2.5"), 0.5);
        assert_eq!(num("poleHeight + lampHeight"), 6.5);
        assert_eq!(num("lampHeight * 2"), 1.0);
        assert_eq!(num("-3*0.25"), -0.75);
        assert_eq!(num("1/6"), 1.0 / 6.0);
        assert_eq!(num("(i + 1) * 50"), 200.0);
        assert_eq!(num("50 / 3"), 50.0 / 3.0);
        assert!((num("sin(i * PI)")).abs() < 1e-12);
        assert!((num("cos(i * PI)") + 1.0).abs() < 1e-12);
        assert_eq!(num("2^3^2"), 512.0);
        assert_eq!(num("max(1, 7, 3)"), 7.0);
        assert_eq!(num("fract(2.75)"), 0.75);
        let r: Vec<f64> = (0..50).map(|i| num(&format!("rand({i})"))).collect();
        assert!(r.iter().all(|&x| (0.0..1.0).contains(&x)));
        assert!(r.iter().sum::<f64>() / 50.0 > 0.3 && r.iter().sum::<f64>() / 50.0 < 0.7);
        assert_ne!(num("rand(3)"), num("rand(4)"));
    }

    #[test]
    fn roads_are_only_bare_identifiers() {
        assert_eq!(
            eval(" mainRoad ", &scope()),
            Ok(Value::Road("mainRoad".into()))
        );
        assert_eq!(
            eval("mainRoad + 1", &scope()),
            Err(ExprError::RoadInArithmetic("mainRoad".into()))
        );
    }

    #[test]
    fn errors_are_specific() {
        assert_eq!(
            eval("nope", &scope()),
            Err(ExprError::UnknownIdentifier("nope".into()))
        );
        assert_eq!(eval("1 +", &scope()), Err(ExprError::UnexpectedEnd));
        assert_eq!(
            eval("1 $ 2", &scope()),
            Err(ExprError::UnexpectedChar('$', 2))
        );
        assert!(matches!(
            eval("(1", &scope()),
            Err(ExprError::UnexpectedEnd)
        ));
        assert!(matches!(
            eval("1 2", &scope()),
            Err(ExprError::UnexpectedToken(_))
        ));
        assert_eq!(
            eval("foo(1)", &scope()),
            Err(ExprError::UnknownFunction("foo".into()))
        );
    }
}
