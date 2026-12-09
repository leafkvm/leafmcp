//! Turns input tool calls into Rhai macro sources for the device, which
//! does the actual HID work (and the keyboard layout mapping) itself.

use std::fmt;

use leafmcp_types::{Error, MacroLimits, MouseAction, Result, ScrollDirection};

/// A Rhai double-quoted string literal. Only escapes Rhai 1.27 understands
/// are produced: `\\ \" \n \r \t` and `\uXXXX` for other control
/// characters; everything else is written as is (Rhai sources are UTF-8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RhaiString(pub String);

impl fmt::Display for RhaiString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for c in self.0.chars() {
            match c {
                '\\' => f.write_str("\\\\")?,
                '"' => f.write_str("\\\"")?,
                '\n' => f.write_str("\\n")?,
                '\r' => f.write_str("\\r")?,
                '\t' => f.write_str("\\t")?,
                c if c.is_control() && (c as u32) <= 0xffff => write!(f, "\\u{:04x}", c as u32)?,
                c if c.is_control() => write!(f, "\\U{:08x}", c as u32)?,
                c => write!(f, "{c}")?,
            }
        }
        f.write_str("\"")
    }
}

/// One macro of a typing job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypingScript {
    pub source: String,
    /// Characters this macro types.
    pub characters: u64,
}

/// Typing text through the device's layout-aware `keyboard::type`.
///
/// The device's layout tables map "\n" to Enter but have no Tab entry, so
/// tabs are pressed here as the Tab key between `keyboard::type` calls.
/// "\r\n" and lone "\r" count as one newline.
#[derive(Debug, Clone)]
pub struct TextTyping {
    pub text: String,
    /// Target layout id; the device setting when unset.
    pub layout: Option<String>,
    pub delay_ms: u32,
    pub tap_ms: u32,
}

/// A piece of the text: a chunk for `keyboard::type` (at most one Rhai
/// string) or a Tab press.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Chunk(String),
    Tab,
}

impl TextTyping {
    /// Macro sources that type the text in order. Usually one; long text
    /// spills into more because of the macro source limit. Each macro
    /// checks all of its text before typing any of it.
    pub fn scripts(&self, limits: &MacroLimits) -> Result<Vec<TypingScript>> {
        let header = self.header();
        // Room for the check, the statements and the array syntax.
        let overhead = header.len() + 256;
        let mut scripts = Vec::new();
        let mut batch: Vec<Piece> = Vec::new();
        let mut batch_bytes = overhead;
        let mut texts = 0usize;
        for piece in self.pieces(limits.rhai_string_bytes) {
            let cost = match &piece {
                // Literal in the array plus `texts[NNN], ` in a statement.
                Piece::Chunk(chunk) => RhaiString(chunk.clone()).to_string().len() + 16,
                Piece::Tab => 48,
            };
            if overhead + cost > limits.macro_source_bytes {
                return Err(Error::InvalidArgument(
                    "text contains characters that cannot be fitted into a macro".to_owned(),
                ));
            }
            let is_chunk = matches!(piece, Piece::Chunk(_));
            if !batch.is_empty()
                && (batch_bytes + cost > limits.macro_source_bytes
                    || (is_chunk && texts >= limits.rhai_array_len))
            {
                scripts.push(self.script(&header, &batch));
                batch.clear();
                batch_bytes = overhead;
                texts = 0;
            }
            batch_bytes += cost;
            texts += usize::from(is_chunk);
            batch.push(piece);
        }
        if !batch.is_empty() {
            scripts.push(self.script(&header, &batch));
        }
        Ok(scripts)
    }

    /// Macros that only run the checks, so a text spanning several macros
    /// fails before the first one types anything.
    pub fn validation_scripts(&self, limits: &MacroLimits) -> Result<Vec<String>> {
        Ok(self
            .scripts(limits)?
            .into_iter()
            .map(|script| {
                let end = script
                    .source
                    .find(Self::CHECKED)
                    .map(|at| at + Self::CHECKED.len())
                    .unwrap_or(script.source.len());
                script.source[..end].to_owned()
            })
            .collect())
    }

    /// Marks the end of the check in a generated macro.
    const CHECKED: &'static str = "// checked\n";

    fn header(&self) -> String {
        let mut header = format!(
            "keyboard::set_tap_speed({tap}, {tap});\nkeyboard::set_type_delay({});\n",
            self.delay_ms,
            tap = self.tap_ms
        );
        if let Some(layout) = &self.layout {
            header.push_str(&format!(
                "keyboard::set_layout({});\n",
                RhaiString(layout.clone())
            ));
        }
        header
    }

    fn script(&self, header: &str, pieces: &[Piece]) -> TypingScript {
        let chunks: Vec<&String> = pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Chunk(chunk) => Some(chunk),
                Piece::Tab => None,
            })
            .collect();
        let literals: Vec<String> = chunks
            .iter()
            .map(|chunk| RhaiString((*chunk).clone()).to_string())
            .collect();
        let mut source = format!(
            "{header}let texts = [{}];\n\
             let unsupported = keyboard::unsupported(texts);\n\
             if unsupported.len() > 0 {{ throw `cannot type ${{unsupported}} with this keyboard layout`; }}\n\
             {}",
            literals.join(", "),
            Self::CHECKED
        );
        if pieces.iter().all(|piece| matches!(piece, Piece::Chunk(_))) {
            // One call: the device reports progress over the whole text.
            source.push_str("keyboard::type(texts);\n");
        } else {
            let mut index = 0usize;
            let mut run: Vec<String> = Vec::new();
            for piece in pieces {
                match piece {
                    Piece::Chunk(_) => {
                        run.push(format!("texts[{index}]"));
                        index += 1;
                    }
                    Piece::Tab => {
                        if !run.is_empty() {
                            source.push_str(&format!("keyboard::type([{}]);\n", run.join(", ")));
                            run.clear();
                        }
                        source.push_str(&format!(
                            "keyboard::tap([Key::TAB]); wait_ms({});\n",
                            self.delay_ms
                        ));
                    }
                }
            }
            if !run.is_empty() {
                source.push_str(&format!("keyboard::type([{}]);\n", run.join(", ")));
            }
        }
        let characters = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Chunk(chunk) => chunk.chars().count() as u64,
                Piece::Tab => 1,
            })
            .sum();
        TypingScript { source, characters }
    }

    /// The normalized text as chunks of at most `max_bytes` (never split
    /// inside a character) and Tab presses.
    fn pieces(&self, max_bytes: usize) -> Vec<Piece> {
        let text = self.text.replace("\r\n", "\n").replace('\r', "\n");
        let mut pieces = Vec::new();
        let mut current = String::new();
        for c in text.chars() {
            if c == '\t' {
                if !current.is_empty() {
                    pieces.push(Piece::Chunk(std::mem::take(&mut current)));
                }
                pieces.push(Piece::Tab);
                continue;
            }
            if current.len() + c.len_utf8() > max_bytes && !current.is_empty() {
                pieces.push(Piece::Chunk(std::mem::take(&mut current)));
            }
            current.push(c);
        }
        if !current.is_empty() {
            pieces.push(Piece::Chunk(current));
        }
        pieces
    }
}

/// A list of key combinations through the device's `keyboard::shortcut`.
#[derive(Debug, Clone)]
pub struct KeyPresses {
    pub keys: Vec<String>,
    pub repeat: u32,
    pub interval_ms: u32,
    pub layout: Option<String>,
    pub tap_ms: u32,
}

impl KeyPresses {
    pub fn script(&self, limits: &MacroLimits) -> Result<String> {
        if self.keys.is_empty() {
            return Err(Error::InvalidArgument("keys is empty".to_owned()));
        }
        if let Some(blank) = self.keys.iter().find(|k| k.trim().is_empty()) {
            return Err(Error::InvalidArgument(format!(
                "empty key combination {blank:?}"
            )));
        }
        let mut script = format!(
            "keyboard::set_tap_speed({tap}, {tap});\n",
            tap = self.tap_ms
        );
        if let Some(layout) = &self.layout {
            script.push_str(&format!(
                "keyboard::set_layout({});\n",
                RhaiString(layout.clone())
            ));
        }
        script.push_str(&format!("for round in 0..{} {{\n", self.repeat.max(1)));
        for key in &self.keys {
            script.push_str(&format!(
                "keyboard::shortcut({}); wait_ms({});\n",
                RhaiString(key.trim().to_owned()),
                self.interval_ms
            ));
        }
        script.push_str("}\n");
        if script.len() > limits.macro_source_bytes {
            return Err(Error::InvalidArgument(
                "too many key combinations for one call".to_owned(),
            ));
        }
        Ok(script)
    }
}

/// Maps pixels of the image last shown to the model onto the absolute HID
/// range 0..=32767, which spans the whole captured frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenGeometry {
    pub source_width: u32,
    pub source_height: u32,
    pub image_width: u32,
    pub image_height: u32,
}

impl ScreenGeometry {
    pub fn to_hid(&self, x: f64, y: f64) -> Result<(i64, i64)> {
        let axis = |value: f64, image: u32, source: u32, name: &str| -> Result<i64> {
            if !value.is_finite() || value < 0.0 || value > f64::from(image) {
                return Err(Error::InvalidArgument(format!(
                    "{name}={value} is outside the screenshot (0..{image})"
                )));
            }
            let source_pixel = value * f64::from(source) / f64::from(image.max(1));
            let span = f64::from(source.max(2) - 1);
            Ok((source_pixel * 32767.0 / span).round().clamp(0.0, 32767.0) as i64)
        };
        Ok((
            axis(x, self.image_width, self.source_width, "x")?,
            axis(y, self.image_height, self.source_height, "y")?,
        ))
    }
}

/// One mouse tool call.
#[derive(Debug, Clone)]
pub struct MouseGesture {
    pub action: MouseAction,
    pub at: Option<(f64, f64)>,
    pub to: Option<(f64, f64)>,
    pub direction: Option<ScrollDirection>,
    pub amount: u32,
    /// Intermediate points of a drag, so targets that track motion follow.
    pub drag_steps: u32,
    /// The device has its relative (boot) mouse enabled. Its wheel takes a
    /// whole scroll in one report. The absolute interface's high-resolution
    /// wheel splits a notch into small reports; servers before the
    /// keyboard::type release wrote them back to back and the host saw only
    /// the last ones, so without the relative wheel the scroll goes notch
    /// by notch, which every server delivers.
    pub relative_wheel: bool,
}

impl MouseGesture {
    pub fn script(&self, geometry: &ScreenGeometry) -> Result<String> {
        let at = match self.at {
            Some((x, y)) => Some(geometry.to_hid(x, y)?),
            None => None,
        };
        let need_at =
            || at.ok_or_else(|| Error::InvalidArgument("this action needs x and y".to_owned()));
        let move_to = |(x, y): (i64, i64)| format!("mouse::move_to({x}, {y});\n");
        let script = match self.action {
            MouseAction::Move => move_to(need_at()?),
            MouseAction::Click => move_to(need_at()?) + "mouse::click(Mouse::LEFT);\n",
            MouseAction::DoubleClick => {
                move_to(need_at()?) + "mouse::click(Mouse::LEFT);\nmouse::click(Mouse::LEFT);\n"
            }
            MouseAction::RightClick => move_to(need_at()?) + "mouse::click(Mouse::RIGHT);\n",
            MouseAction::MiddleClick => move_to(need_at()?) + "mouse::click(Mouse::MIDDLE);\n",
            MouseAction::Drag => {
                let from = need_at()?;
                let (to_x, to_y) = self
                    .to
                    .ok_or_else(|| Error::InvalidArgument("drag needs to_x and to_y".to_owned()))?;
                let to = geometry.to_hid(to_x, to_y)?;
                let mut script = move_to(from) + "mouse::press(Mouse::LEFT);\nwait_ms(50);\n";
                let steps = self.drag_steps.max(1);
                for step in 1..=steps {
                    let t = f64::from(step) / f64::from(steps);
                    let point = (
                        (from.0 as f64 + (to.0 - from.0) as f64 * t).round() as i64,
                        (from.1 as f64 + (to.1 - from.1) as f64 * t).round() as i64,
                    );
                    script.push_str(&move_to(point));
                    script.push_str("wait_ms(15);\n");
                }
                script + "mouse::release(Mouse::LEFT);\n"
            }
            MouseAction::Scroll => {
                let direction = self
                    .direction
                    .ok_or_else(|| Error::InvalidArgument("scroll needs a direction".to_owned()))?;
                let notches = i64::from(self.amount.clamp(1, 127));
                // HID wheels: positive Y is up (away from the user), positive X right.
                let (dx, dy) = match direction {
                    ScrollDirection::Up => (0, notches),
                    ScrollDirection::Down => (0, -notches),
                    ScrollDirection::Right => (notches, 0),
                    ScrollDirection::Left => (-notches, 0),
                };
                // The target scrolls whatever is under the pointer; give the
                // move a moment to reach the host before the wheel report
                // replaces it.
                let mut script = at
                    .map(|point| move_to(point) + "wait_ms(50);\n")
                    .unwrap_or_default();
                if self.relative_wheel && dx == 0 {
                    // A zero relative move switches the macro to the boot
                    // mouse, whose wheel takes all notches in one report.
                    script.push_str(&format!(
                        "mouse::move_by(0, 0);\nwait_ms(50);\nmouse::scroll(0, {dy});\n"
                    ));
                } else {
                    let (step_x, step_y) = (dx.signum(), dy.signum());
                    script.push_str(&format!(
                        "for notch in 0..{notches} {{ mouse::scroll({step_x}, {step_y}); wait_ms(40); }}\n"
                    ));
                }
                script
            }
        };
        Ok(script)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> MacroLimits {
        MacroLimits {
            rhai_string_bytes: 4096,
            macro_source_bytes: 16 * 1024,
            rhai_array_len: 256,
        }
    }

    #[test]
    fn rhai_strings_escape_only_what_rhai_knows() {
        let s = RhaiString("a\"b\\c\nd\re\tf\u{1}g\u{7f}é😀".to_owned()).to_string();
        assert_eq!(s, "\"a\\\"b\\\\c\\nd\\re\\tf\\u0001g\\u007fé😀\"");
    }

    #[test]
    fn typing_splits_on_character_boundaries_and_source_limits() -> Result<()> {
        let typing = TextTyping {
            text: "é".repeat(3000), // 6000 bytes
            layout: Some("fr-FR".to_owned()),
            delay_ms: 5,
            tap_ms: 20,
        };
        let scripts = typing.scripts(&limits())?;
        assert_eq!(scripts.len(), 1);
        let script = &scripts[0].source;
        assert_eq!(scripts[0].characters, 3000);
        assert!(script.starts_with("keyboard::set_tap_speed(20, 20);\nkeyboard::set_type_delay(5);\nkeyboard::set_layout(\"fr-FR\");\n"));
        // 4096 bytes hold 2048 two-byte characters; the rest goes in a second string.
        assert!(script.contains(&format!(
            "let texts = [\"{}\", \"{}\"];",
            "é".repeat(2048),
            "é".repeat(952)
        )));
        assert!(script.ends_with("// checked\nkeyboard::type(texts);\n"));

        let long = TextTyping {
            text: "x".repeat(40_000),
            ..typing.clone()
        };
        let scripts = long.scripts(&limits())?;
        assert!(scripts.len() >= 3);
        assert!(scripts.iter().all(|s| s.source.len() <= 16 * 1024));
        // Every x of the text, minus the one in each mention of `texts`.
        let typed: usize = scripts
            .iter()
            .map(|s| s.source.matches('x').count() - s.source.matches("texts").count())
            .sum();
        assert_eq!(typed, 40_000);
        assert_eq!(scripts.iter().map(|s| s.characters).sum::<u64>(), 40_000);
        let checks = long.validation_scripts(&limits())?;
        assert_eq!(checks.len(), scripts.len());
        assert!(
            checks
                .iter()
                .all(|s| s.contains("keyboard::unsupported(texts)")
                    && !s.contains("keyboard::type("))
        );
        Ok(())
    }

    #[test]
    fn tabs_are_key_presses_and_carriage_returns_fold_into_newlines() -> Result<()> {
        let typing = TextTyping {
            text: "a\tb\r\nc\rd\t".to_owned(),
            layout: None,
            delay_ms: 7,
            tap_ms: 20,
        };
        let scripts = typing.scripts(&limits())?;
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0].characters, 8); // a, tab, b, \n, c, \n, d, tab
        assert!(scripts[0].source.ends_with(
            "let texts = [\"a\", \"b\\nc\\nd\"];\n\
             let unsupported = keyboard::unsupported(texts);\n\
             if unsupported.len() > 0 { throw `cannot type ${unsupported} with this keyboard layout`; }\n\
             // checked\n\
             keyboard::type([texts[0]]);\n\
             keyboard::tap([Key::TAB]); wait_ms(7);\n\
             keyboard::type([texts[1]]);\n\
             keyboard::tap([Key::TAB]); wait_ms(7);\n"
        ));
        Ok(())
    }

    #[test]
    fn key_presses_become_shortcut_calls() -> Result<()> {
        let presses = KeyPresses {
            keys: vec!["ctrl+alt+delete".to_owned(), "\"".to_owned()],
            repeat: 2,
            interval_ms: 50,
            layout: None,
            tap_ms: 20,
        };
        assert_eq!(
            presses.script(&limits())?,
            "keyboard::set_tap_speed(20, 20);\nfor round in 0..2 {\nkeyboard::shortcut(\"ctrl+alt+delete\"); wait_ms(50);\nkeyboard::shortcut(\"\\\"\"); wait_ms(50);\n}\n"
        );
        assert!(
            KeyPresses {
                keys: vec![" ".to_owned()],
                ..presses
            }
            .script(&limits())
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn geometry_maps_scaled_pixels_to_hid() -> Result<()> {
        let g = ScreenGeometry {
            source_width: 1920,
            source_height: 1080,
            image_width: 1280,
            image_height: 720,
        };
        assert_eq!(g.to_hid(0.0, 0.0)?, (0, 0));
        assert_eq!(g.to_hid(1280.0, 720.0)?, (32767, 32767));
        // Centre of a 1280-wide image is source x=960 of 1919.
        assert_eq!(
            g.to_hid(640.0, 360.0)?.0,
            (960.0 * 32767.0 / 1919.0_f64).round() as i64
        );
        assert!(g.to_hid(-1.0, 0.0).is_err());
        assert!(g.to_hid(0.0, 721.0).is_err());
        Ok(())
    }

    #[test]
    fn gestures() -> Result<()> {
        let g = ScreenGeometry {
            source_width: 101,
            source_height: 101,
            image_width: 101,
            image_height: 101,
        };
        let click = MouseGesture {
            action: MouseAction::Click,
            at: Some((50.0, 100.0)),
            to: None,
            direction: None,
            amount: 3,
            drag_steps: 4,
            relative_wheel: true,
        };
        assert_eq!(
            click.script(&g)?,
            "mouse::move_to(16384, 32767);\nmouse::click(Mouse::LEFT);\n"
        );
        let scroll = MouseGesture {
            action: MouseAction::Scroll,
            at: None,
            direction: Some(ScrollDirection::Down),
            ..click.clone()
        };
        assert_eq!(
            scroll.script(&g)?,
            "mouse::move_by(0, 0);\nwait_ms(50);\nmouse::scroll(0, -3);\n"
        );
        let pan = MouseGesture {
            direction: Some(ScrollDirection::Left),
            ..scroll.clone()
        };
        assert_eq!(
            pan.script(&g)?,
            "for notch in 0..3 { mouse::scroll(-1, 0); wait_ms(40); }\n"
        );
        let absolute = MouseGesture {
            relative_wheel: false,
            at: Some((0.0, 0.0)),
            ..scroll.clone()
        };
        assert_eq!(
            absolute.script(&g)?,
            "mouse::move_to(0, 0);\nwait_ms(50);\nfor notch in 0..3 { mouse::scroll(0, -1); wait_ms(40); }\n"
        );
        let drag = MouseGesture {
            action: MouseAction::Drag,
            to: Some((0.0, 0.0)),
            ..click.clone()
        };
        let script = drag.script(&g)?;
        assert!(script.starts_with("mouse::move_to(16384, 32767);\nmouse::press(Mouse::LEFT);"));
        assert!(
            script.ends_with("mouse::move_to(0, 0);\nwait_ms(15);\nmouse::release(Mouse::LEFT);\n")
        );
        assert!(
            MouseGesture {
                action: MouseAction::Click,
                at: None,
                ..click
            }
            .script(&g)
            .is_err()
        );
        Ok(())
    }

    /// An engine configured like the device's macro sandbox (same Rhai
    /// version and features, strict variables, the same module names), so
    /// generated scripts are checked by the parser that will run them.
    fn device_engine() -> rhai::Engine {
        let mut engine = rhai::Engine::new_raw();
        rhai::packages::Package::register_into_engine(
            &rhai::packages::CorePackage::new(),
            &mut engine,
        );
        rhai::packages::Package::register_into_engine(
            &rhai::packages::BasicArrayPackage::new(),
            &mut engine,
        );
        engine.set_strict_variables(true);
        engine.set_optimization_level(rhai::OptimizationLevel::None);
        engine.set_max_string_size(4096);
        engine.set_max_array_size(256);
        let mut mouse = rhai::Module::new();
        for name in ["LEFT", "RIGHT", "MIDDLE"] {
            mouse.set_var(name, 1 as rhai::INT);
        }
        engine.register_static_module("Mouse", mouse.into());
        engine.register_static_module("Key", rhai::Module::new().into());
        engine.register_static_module("keyboard", rhai::Module::new().into());
        engine.register_static_module("mouse", rhai::Module::new().into());
        engine
    }

    #[test]
    fn generated_scripts_compile_on_the_device_engine() -> Result<()> {
        let engine = device_engine();
        let compile = |script: &str| {
            engine
                .compile(script)
                .map(|_| ())
                .map_err(|e| Error::Other(format!("{e}\n{script}")))
        };
        let typing = TextTyping {
            text: "plain \"quoted\" back\\slash\nline\ttab\r\n \u{1} é😀".repeat(200),
            layout: Some("de-DE".to_owned()),
            delay_ms: 5,
            tap_ms: 20,
        };
        for script in typing.scripts(&limits())? {
            compile(&script.source)?;
        }
        for script in typing.validation_scripts(&limits())? {
            compile(&script)?;
        }
        let presses = KeyPresses {
            keys: vec![
                "ctrl+alt+delete".to_owned(),
                "\"".to_owned(),
                "\\".to_owned(),
            ],
            repeat: 3,
            interval_ms: 50,
            layout: Some("fr-FR".to_owned()),
            tap_ms: 20,
        };
        compile(&presses.script(&limits())?)?;
        let g = ScreenGeometry {
            source_width: 1920,
            source_height: 1080,
            image_width: 1280,
            image_height: 720,
        };
        for action in [
            MouseAction::Move,
            MouseAction::Click,
            MouseAction::DoubleClick,
            MouseAction::RightClick,
            MouseAction::MiddleClick,
            MouseAction::Drag,
            MouseAction::Scroll,
        ] {
            let gesture = MouseGesture {
                action,
                at: Some((10.0, 20.0)),
                to: Some((300.0, 400.0)),
                direction: Some(ScrollDirection::Up),
                amount: 5,
                drag_steps: 10,
                relative_wheel: action == MouseAction::Scroll,
            };
            compile(&gesture.script(&g)?)?;
        }
        Ok(())
    }
}
