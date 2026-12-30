<h1 align="center">
  <img src="docs/banner.png" alt="Drivey — the twilight drive, as a screen saver for macOS and Windows" width="820">
</h1>

**Take your rig out for a relaxing drive with the Drivey screen saver.**

[![Licence][badge-licence]](./LICENSE)
[![Rust][badge-rust]](https://www.rust-lang.org/)
[![Release][badge-release]](../../releases)
[![Build][badge-ci]](../../actions/workflows/release.yml)
[![Platforms][badge-platforms]](../../releases)
[![ᐰ](docs/paai.svg)](../../releases)

In 2005 Mark Pursey wrote [Drivey](http://web.archive.org/web/20211022163339/https://drivey.com/),
a small demo of a drive at dusk: roads, posts, wires, overpasses and cities
cut out of a duotone haze, with a car that steers itself and traffic that
comes the other way. Rezmason brought it to the browser as
[Drivey.js](https://github.com/Rezmason/drivey). This is that drive as a
native screen saver for macOS and Windows, written in Rust, with every
original level built in.

<img src="docs/industrial-zone.png" alt="The Industrial Zone: a dark road under an orange sky, wires and posts converging on the horizon" width="820">

<sub>The Industrial Zone, the level it starts on. The other seven are a surprise.</sub>

<img src="docs/panorama.png" alt="Three monitors side by side: the Industrial Zone's road ahead on the middle one, the overpass and fences carrying on across the left and right ones" width="820">

<sub>With three monitors, you get a cockpit-like view that surrounds you.</sub>

<img src="docs/city-panorama.png" alt="Three monitors side by side at night: a highway into the City, lit windows and shopfronts on the towers either side, a spired tower and a billboard ahead" width="820">

<sub>The City at night, in the Cartoon look.</sub>

---

## Install

**[⬇ Download the latest release](../../releases)**

**Windows:** run `Drivey-Setup-x.x.x.exe`. It installs for the current user,
asks for no administrator rights, and offers to make Drivey the active
screen saver. Windows lists such a saver only while it is the selected
one: after picking another, choose **Use Drivey as screen saver** in the
Start menu to get it back. Choose **Install for all users** at the start
(it asks for administrator rights) and Drivey stays in the list for good.
Windows will say *"unknown publisher"*: click **More info →
Run anyway**. That warning appears for every small free tool that has not
paid for a signing certificate. Prefer no installer? The zip holds the bare
`Drivey.scr`; right-click it and choose **Install**.

**macOS:** unzip `Drivey.saver-x.x.x.zip` and double-click `Drivey.saver`.
System Settings offers to install it, for you or for everyone. The bundle
is not notarized, so macOS may refuse it as from an unidentified developer;
if it does, clear the quarantine flag once and try again:

```
xattr -dr com.apple.quarantine ~/Downloads/Drivey.saver
```

Then pick Drivey under **System Settings → Wallpaper → Screen Saver**.

## What you'll see

Nine levels, all from the original except the last:

| | |
|---|---|
| **The Industrial Zone** | Orange sky, wires, lamps, an overpass. The showcase, and the default. |
| **The Deep Dark Night** | The first Drivey level: black, a grey road and nothing else. |
| **The Tunnel** | A green tube with a line of lights overhead. |
| **The City** | A blue highway between dark towers and streets of low-rise blocks, under clouds; windows and shopfronts light up at dusk, billboards line the road, and a helicopter and airliners cross the sky. |
| **Central Systems Matrix** | A black plain, a magenta horizon, signs. |
| **A Cliffside Beach** | A teal coast road under the cliffs, with white-sailed yachts drifting far out and bright hot-air balloons overhead; a striped lighthouse on a headland sweeps its beam at night. |
| **The Indian Pacific** | Rails across a rust-red desert under a pale sky, past buttes and mesas, saguaros, a telegraph line and a small frontier town; the one level in daylight. Now and then a steam train passes the other way, 19th-century balloons drift overhead, and Robur's flying ship sometimes keeps pace beside the line. |
| **Overpass** | Concrete ramps, bridges and guard rails under a green sky, with yachts sailing the river below and hot-air balloons above. |
| **The Star Gate** | New here: a wormhole after the film, two ribbons of cloud above and below and a starfield around. |

Eight other cars share the road by default, some of them coming the other
way (on the railway, steam trains instead, unless Other cars is none); the car holds about 70 mph and never crashes. Pick one level and it
stays on, or choose **Random** and they change every few minutes with a
fade.

## Settings

The Options sheet on the Mac and the Settings button in the Windows
screen saver control panel open the same dialog:

- **Level**: one of the nine, or Random (then **minutes per level** matters).
- **Speed**: 55 to 85 mph.
- **Other cars**: none, a few, more, plenty.
- **Driving side**: right or left.
- **Dashboard**: the original's gauges and steering wheel in the driver's
  view; in the Star Gate, a starship cockpit instead. Off by default.
- **Look**: Cartoon, the default, coloured like the sky outside in
  bold colours: dark violet at night, purple and red at dawn, blue at
  midday with yellow and white road lines, gold and deep red at sunset,
  following the real sunrise and sunset for the season (it works out
  where the sun is from the clock and the time zone, never your
  location); Normal, the original's dusk; Blueprint, every piece
  outlined in pale lines on Prussian blue, after Drivey.js's wireframe
  mode; Retro wireframe, a green vector display with every edge glowing
  and the other cars in red; or
  Technicolor, the usual dusk with its colour slowly turning through the
  rainbow, once every three minutes.
- **Time of day**: follow the real time, or hold one all day: Original,
  the original's dusk in each level's classic colours with the lights on,
  in the Cartoon look too; or dawn, midday, sunset, dusk or night, which
  set the Cartoon look's sky and when its lights and windows come on. In
  every look the time decides whether the weather and the stars are a
  day's or a night's.
- **Weather and effects**: on by default, on the open-road levels. Now and then
  clouds gather, often behind the car first, so they come into view on a
  bend; at night they bring light rain, snow in a cold place's winter, or
  a storm with lightning, and by day they are white and fair. Clear
  nights have the real stars, as they stand over your time zone's city
  and turning through the night, a meteor now and then, and on rare
  nights a comet.
- **Screens**: one checkbox per monitor, left to right. Untick the ones
  you want to keep using: on Windows the saver leaves them uncovered and
  the mouse works there without ending it; on macOS, where the system
  covers every screen, they stay black. At least one is always on.

They live in `settings.toml`, a small text file, under
`~/Library/Application Support/Drivey/` on the Mac (the saver keeps its
copy in its sandbox container, which the Options sheet edits) and
`%APPDATA%\Drivey\` on Windows. The file holds two settings the dialogs
do not show: `fps`, 30 by default, 0 for the display's rate; and `camera`
for the middle screen, `"driver"` by default, or `"hood"` or `"chase"`
(behind the car). Side screens always continue the view sideways.

**Options always work on macOS.** Drivey automatically handles a macOS quirk that can prevent screen saver settings from opening, ensuring you can always access and change your options without restarting System Settings.

## Questions

**How much does it cost to run?** Little. It draws 30 frames a second from
a timer at idle priority, about a tenth of one CPU core for one
screen, and the GPU does the rest. The Star Gate is the heaviest level by
far; the others are a few hundred thousand triangles.

<img src="docs/pipeline.jpg" alt="The rendering pipeline: a 30 Hz timer on an idle-priority thread, about a tenth of one CPU core per screen, and the GPU doing the rest" width="820">

**Several monitors?** Yes. The main one looks ahead and the ones to its left
and right continue the view, as if the monitors stood round you like a
cockpit: lines meet at the seams, also between monitors of different
widths, and the three together span at most 200°, so the view never wraps
round behind the car (with three screens the middle one sees a narrower,
closer view than a single screen does). Any further monitors stay black.
The Screens checkboxes in the settings take monitors out of the saver
altogether: on Windows the desktop stays visible and usable on them.

**It exits as soon as it starts.** It exits on any key, click, wheel or
mouse movement, like every screen saver, with two exceptions: the first
second after its windows appear, and modifier keys pressed on their own
(Alt, AltGr, Ctrl, Shift, Win). Keyboard utilities that hook a modifier
can report it as pressed with nobody at the keyboard. If it still exits
early, the log says which input ended it.

**Something went wrong. What should I send?** The log: `drivey-scr.log`
beside the settings file on Windows, and on the Mac
`~/Library/Containers/com.apple.ScreenSaver.Engine.legacyScreenSaver/Data/Library/Logs/Drivey/saver.log`
(or `/usr/bin/log show --last 1h --predicate 'subsystem == "com.kay-dutch.drivey"'`;
the full path matters, since zsh has a `log` command of its own).

**Can I run it as a program?** `drivey-scr --window` opens it in a window:
Esc or Q quits, Space or N skips to the next level, S saves a screenshot.
`--test 3` tiles three pretend monitors on one screen, and `--dump out.png
--level StarGate --seconds 20` renders one frame without a window.

## Building it

Rust stable, then:

```
cargo run --release -- --window
scripts/build-mac-saver.sh install            # macOS: builds and installs Drivey.saver
scripts\build-windows-scr.ps1 -Install        # Windows: builds and installs Drivey.scr
```

The levels are the original Drivey files in `levels/`, built into the
binary; `--levels-dir levels` reads them from disk for editing, and
`--level path/to/file.html` loads any file. The Star Gate adds `rand(x)`
and `fract(x)` to the expression language, a `profile` attribute for a
road that climbs and dives, and `traffic="false"`. Features may name
shapes to keep out of (`avoid="overpassSpans"`): the Industrial Zone's
street lights no longer grow through its overpasses.

Releases are cut by tagging: bump the version in `Cargo.toml`, `git tag
v0.1.0`, push the tag, and the `release` workflow builds the installer, the
zips and the checksums.

## Credits

Drivey is Mark Pursey's (2005); Drivey.js, the source this port follows, is
[Rezmason](https://github.com/Rezmason/drivey)'s. The screen saver shell
comes from [NoSignal](https://github.com/kay-dutch/nosignal-scr) (MIT). The
Star Gate is after the film's wormhole, modelled by eye. The Cartoon look
finds the sun with city coordinates from the tz database (public domain)
and Windows' time zone names from the Unicode CLDR (Unicode License v3).
The night sky's stars come from the [HYG database](https://github.com/astronexus/HYG-Database)
by David Nash (CC BY-SA 4.0).

GPL-3.0-or-later, like Drivey.js: see [LICENSE](LICENSE).

If the drive keeps you company, [support the project on Patreon](https://patreon.com/k_dutch).

[badge-licence]: https://img.shields.io/github/license/kay-dutch/drivey-scr?style=for-the-badge&color=F58F2A
[badge-rust]: https://img.shields.io/badge/Rust-%23000000.svg?style=for-the-badge&logo=rust&logoColor=white
[badge-release]: https://img.shields.io/github/v/release/kay-dutch/drivey-scr?style=for-the-badge&color=F58F2A&label=release
[badge-ci]: https://img.shields.io/github/actions/workflow/status/kay-dutch/drivey-scr/release.yml?style=for-the-badge&label=build
[badge-platforms]: https://img.shields.io/badge/macOS%20%7C%20Windows-screen%20saver-F58F2A?style=for-the-badge
