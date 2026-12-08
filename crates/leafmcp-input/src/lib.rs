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
#[derive(Debug, Clone)]
pub struct TextTyping {
    pub text: String,
    /// Target layout id; the device setting when unset.
    pub layout: Option<String>,
    pub delay_ms: u32,
    pub tap_ms: u32,
}

impl TextTyping {
    /// Macro sources that type the text in order. Usually one; long text
    /// spills into more because of the macro source limit.
    pub fn scripts(&self, limits: &MacroLimits) -> Result<Vec<TypingScript>> {
        let header = self.header();
        // `keyboard::type([` + `]);` plus a newline.
        let frame = header.len() + "keyboard::type([]);\n".len();
        let mut scripts = Vec::new();
        let mut batch: Vec<String> = Vec::new();
        let mut batch_bytes = frame;
        let mut batch_chars = 0u64;
        for chunk in self.chunks(limits.rhai_string_bytes) {
            let characters = chunk.chars().count() as u64;
            let literal = RhaiString(chunk).to_string();
            let cost = literal.len() + 2; // ", "
            if literal.len() + frame > limits.macro_source_bytes {
                return Err(Error::InvalidArgument(
                    "text contains characters that cannot be fitted into a macro".to_owned(),
                ));
            }
            if !batch.is_empty()
                && (batch_bytes + cost > limits.macro_source_bytes
                    || batch.len() >= limits.rhai_array_len)
            {
                scripts.push(TypingScript {
                    source: Self::script(&header, &batch),
                    characters: batch_chars,
                });
                batch.clear();
                batch_bytes = frame;
                batch_chars = 0;
            }
            batch_bytes += cost;
            batch_chars += characters;
            batch.push(literal);
        }
        if !batch.is_empty() {
            scripts.push(TypingScript {
                source: Self::script(&header, &batch),
                characters: batch_chars,
            });
        }
        Ok(scripts)
    }

    /// One macro that fails, before anything is typed, if any part of the
    /// text cannot be typed in the target layout. Needed only when the text
    /// spans several macros: each `keyboard::type` call checks its own text.
    pub fn validation_scripts(&self, limits: &MacroLimits) -> Result<Vec<String>> {
        Ok(self
            .scripts(limits)?
            .into_iter()
            .map(|script| {
                script.source.replace(
                    "keyboard::type([",
                    "let unsupported = keyboard::unsupported([",
                ) + "if unsupported.len() > 0 { throw `cannot type ${unsupported} in this keyboard layout`; }\n"
            })
            .collect())
    }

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

    fn script(header: &str, literals: &[String]) -> String {
        format!("{header}keyboard::type([{}]);\n", literals.join(", "))
    }

    /// Splits the text into pieces of at most `max_bytes`, never inside a
    /// character.
    fn chunks(&self, max_bytes: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        let mut current = String::new();
        for c in self.text.chars() {
            if current.len() + c.len_utf8() > max_bytes && !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            current.push(c);
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        chunks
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
        script.push_str(&format!("for _ in 0..{} {{\n", self.repeat.max(1)));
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
                let mut script = at.map(move_to).unwrap_or_default();
                script.push_str(&format!("mouse::scroll({dx}, {dy});\n"));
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
        // 4096 is not a multiple of 2-byte characters' boundary issues: 2048 + 952.
        assert!(script.contains(&format!(
            "\"{}\", \"{}\"",
            "é".repeat(2048),
            "é".repeat(952)
        )));

        let long = TextTyping {
            text: "x".repeat(40_000),
            ..typing.clone()
        };
        let scripts = long.scripts(&limits())?;
        assert!(scripts.len() >= 3);
        assert!(scripts.iter().all(|s| s.source.len() <= 16 * 1024));
        let typed: usize = scripts.iter().map(|s| s.source.matches('x').count()).sum();
        assert_eq!(typed, 40_000);
        assert_eq!(scripts.iter().map(|s| s.characters).sum::<u64>(), 40_000);
        let checks = long.validation_scripts(&limits())?;
        assert_eq!(checks.len(), scripts.len());
        assert!(
            checks
                .iter()
                .all(|s| s.contains("keyboard::unsupported([") && !s.contains("keyboard::type("))
        );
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
            "keyboard::set_tap_speed(20, 20);\nfor _ in 0..2 {\nkeyboard::shortcut(\"ctrl+alt+delete\"); wait_ms(50);\nkeyboard::shortcut(\"\\\"\"); wait_ms(50);\n}\n"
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
        assert_eq!(scroll.script(&g)?, "mouse::scroll(0, -3);\n");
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
}
