//! Brigadier-style command reader, dispatcher, and tab-completion engine
//! adapted from `horizon-command/src/lib.rs` for Starforge multiplayer & debug commands.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    pub message: String,
    pub cursor: usize,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at position {})", self.message, self.cursor)
    }
}

impl std::error::Error for CommandError {}

pub type CmdResult<T> = Result<T, CommandError>;

/// Cursor-based argument reader (mirrors `horizon_command::Reader`).
pub struct Reader<'a> {
    input: &'a str,
    cursor: usize,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, cursor: 0 }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn remaining(&self) -> &'a str {
        &self.input[self.cursor..]
    }

    pub fn can_read(&self) -> bool {
        self.cursor < self.input.len()
    }

    pub fn skip_whitespace(&mut self) {
        while let Some(ch) = self.remaining().chars().next() {
            if ch.is_whitespace() {
                self.cursor += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    pub fn read_word(&mut self) -> CmdResult<&'a str> {
        self.skip_whitespace();
        let start = self.cursor;
        while let Some(ch) = self.remaining().chars().next() {
            if ch.is_whitespace() {
                break;
            }
            self.cursor += ch.len_utf8();
        }
        if self.cursor == start {
            return Err(CommandError {
                message: "expected argument".into(),
                cursor: start,
            });
        }
        Ok(&self.input[start..self.cursor])
    }

    pub fn read_i64(&mut self) -> CmdResult<i64> {
        let start = self.cursor;
        let w = self.read_word()?;
        w.parse::<i64>().map_err(|_| CommandError {
            message: format!("expected integer, got '{w}'"),
            cursor: start,
        })
    }

    pub fn read_f32(&mut self) -> CmdResult<f32> {
        let start = self.cursor;
        let w = self.read_word()?;
        w.parse::<f32>().map_err(|_| CommandError {
            message: format!("expected number, got '{w}'"),
            cursor: start,
        })
    }

    pub fn read_rest(&mut self) -> &'a str {
        self.skip_whitespace();
        let rest = self.remaining();
        self.cursor = self.input.len();
        rest
    }
}

pub type CommandHandler<S> =
    Box<dyn Fn(&mut S, &mut Reader<'_>) -> CmdResult<String> + Send + Sync>;

pub struct CommandSpec<S> {
    pub name: String,
    pub usage: String,
    pub help: String,
    pub requires_host: bool,
    pub handler: CommandHandler<S>,
}

/// Command tree dispatcher with permission gating and prefix tab completion.
pub struct Dispatcher<S> {
    commands: BTreeMap<String, CommandSpec<S>>,
}

impl<S> Default for Dispatcher<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> Dispatcher<S> {
    pub fn new() -> Self {
        Self {
            commands: BTreeMap::new(),
        }
    }

    pub fn register<F>(
        &mut self,
        name: &str,
        usage: &str,
        help: &str,
        requires_host: bool,
        handler: F,
    ) where
        F: Fn(&mut S, &mut Reader<'_>) -> CmdResult<String> + Send + Sync + 'static,
    {
        self.commands.insert(
            name.to_ascii_lowercase(),
            CommandSpec {
                name: name.to_ascii_lowercase(),
                usage: usage.to_string(),
                help: help.to_string(),
                requires_host,
                handler: Box::new(handler),
            },
        );
    }

    pub fn dispatch(&self, state: &mut S, raw_line: &str, is_host: bool) -> CmdResult<String> {
        let trimmed = raw_line.trim().strip_prefix('/').unwrap_or(raw_line.trim());
        let mut reader = Reader::new(trimmed);
        let cmd = reader.read_word()?.to_ascii_lowercase();
        if cmd == "help" {
            let mut lines = Vec::new();
            for spec in self.commands.values() {
                if !spec.requires_host || is_host {
                    lines.push(format!("/{} {} — {}", spec.name, spec.usage, spec.help));
                }
            }
            return Ok(lines.join("\n"));
        }
        let spec = self.commands.get(&cmd).ok_or_else(|| CommandError {
            message: format!("unknown command '/{cmd}' (type /help)"),
            cursor: 0,
        })?;
        if spec.requires_host && !is_host {
            return Err(CommandError {
                message: format!("permission denied for '/{cmd}' (host only)"),
                cursor: 0,
            });
        }
        (spec.handler)(state, &mut reader)
    }

    /// Return sorted tab-completion suggestions for a partial slash-command prefix.
    pub fn suggest(&self, prefix: &str, is_host: bool) -> Vec<String> {
        let p = prefix
            .trim()
            .strip_prefix('/')
            .unwrap_or(prefix.trim())
            .to_ascii_lowercase();
        let mut out: Vec<String> = self
            .commands
            .values()
            .filter(|s| (!s.requires_host || is_host) && s.name.starts_with(&p))
            .map(|s| format!("/{}", s.name))
            .collect();
        if "help".starts_with(&p) {
            out.push("/help".into());
        }
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_dispatch_and_suggest() {
        let mut d: Dispatcher<i64> = Dispatcher::new();
        d.register("add", "<n>", "add to counter", false, |s, r| {
            let n = r.read_i64()?;
            *s += n;
            Ok(format!("counter={}", *s))
        });
        d.register("kick", "<player>", "kick player", true, |_s, r| {
            let p = r.read_word()?;
            Ok(format!("kicked {p}"))
        });
        let mut state = 10;
        assert_eq!(
            d.dispatch(&mut state, "/add 5", false).unwrap(),
            "counter=15"
        );
        assert!(d.dispatch(&mut state, "/kick bob", false).is_err());
        assert_eq!(
            d.dispatch(&mut state, "/kick bob", true).unwrap(),
            "kicked bob"
        );
        assert_eq!(d.suggest("/k", true), vec!["/kick"]);
        assert!(d.suggest("/k", false).is_empty());
    }
}
