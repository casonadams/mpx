//! Argument matching is independent of process lookup and of the shell.
//! Never parse rendered terminal text or split a command string on spaces.
use super::rule::{Arity, Rule, Word};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub argv: Vec<String>,
    // Check resolved paths a second time right before restarting. The
    // lexical checks below deliberately work without filesystem access.
    pub(super) paths: Vec<(PathBuf, PathBuf)>,
}

fn expand(path: &str, home: &Path) -> PathBuf {
    if let Ok(rest) = Path::new(path).strip_prefix("~") {
        home.join(rest)
    } else {
        path.into()
    }
}

fn clean(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

fn safe_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && !value.starts_with(['-', '/'])
        && value.split('/').all(|s| !matches!(s, "" | "." | ".."))
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"./_-".contains(&c))
}

impl Word {
    fn matches(&self, value: &str, home: &Path, cwd: &Path, detect: bool, plan: &mut Plan) -> bool {
        match self {
            Self::Literal(choices) => choices.iter().any(|s| s == value),
            Self::Any => detect && !value.is_empty() && !value.starts_with('-'),
            Self::Uuid(prefix) => value
                .strip_prefix(prefix)
                .is_some_and(|id| id.len() == 36 && uuid::Uuid::try_parse(id).is_ok()),
            Self::Id(prefix) => value.strip_prefix(prefix).is_some_and(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            }),
            Self::Name(prefix) => value.strip_prefix(prefix).is_some_and(safe_name),
            Self::Under(root) => {
                let base = expand(root, home);
                let path = if detect {
                    cwd.join(value)
                } else {
                    PathBuf::from(value)
                };
                if value.is_empty()
                    || value.starts_with('-')
                    || !clean(&path)
                    || path == base
                    || !path.starts_with(&base)
                {
                    return false;
                }
                plan.paths.push((base, path));
                true
            }
        }
    }
}

type Decision<T> = Result<T, &'static str>;

impl Rule {
    pub(super) fn choice(&self, word: &str) -> Option<String> {
        let path = Path::new(word);
        if path.is_absolute() {
            let name = path.file_name()?.to_str()?;
            if self.programs.iter().any(|p| p == word || p == name) {
                return Some(word.into());
            }
        } else if !word.contains(['/', '\\']) {
            return self
                .programs
                .iter()
                .find(|p| {
                    *p == word || Path::new(p).file_name().and_then(|f| f.to_str()) == Some(word)
                })
                .cloned();
        }
        None
    }

    /// Consume exactly one flag (including inline --flag=value or separate
    /// operands). Dropping a flag also drops every operand it consumed.
    fn take_flag(&self, rest: &[String], keep: &mut Vec<String>) -> Decision<usize> {
        let word = rest.first().ok_or("flag_value")?;
        let (key, inline) = match word.split_once('=') {
            Some((name, _)) if name.starts_with("--") => (name, 1),
            _ => (word.as_str(), 0),
        };
        let flag = self
            .flags
            .as_ref()
            .and_then(|flags| flags.get(key))
            .ok_or("flag_not_listed")?;
        let non_option = |s: &String| !s.starts_with('-');
        let count = match flag.arity {
            Arity::Count(n) => n.checked_sub(inline).ok_or("flag_value")?,
            Arity::Optional => usize::from(inline == 0 && rest.get(1).is_some_and(non_option)),
            Arity::Many => rest[1..].iter().take_while(|s| non_option(s)).count(),
        };
        let args = rest.get(..=count).ok_or("flag_value")?;
        if flag.keep {
            keep.extend_from_slice(args)
        }
        Ok(count + 1)
    }

    fn options(&self, mut args: &[String]) -> Decision<Vec<String>> {
        let mut output = Vec::new();
        let mut first = true;
        while let Some(word) = args.first() {
            if word == "--" {
                break;
            }
            let count = if word.starts_with('-') && word != "-" {
                self.take_flag(args, &mut output)?
            } else {
                if first && self.except.contains(word) {
                    return Err("word_excepted");
                }
                first = false;
                1
            };
            args = &args[count..];
        }
        Ok(output)
    }

    fn command(
        &self,
        args: &[String],
        home: &Path,
        cwd: &Path,
        plan: &mut Plan,
    ) -> Decision<usize> {
        let mut i = 1;
        let program = args.first().ok_or("no_rule")?;
        let mut chosen = self.choice(program).ok_or("no_rule")?;
        if self.detect
            && let Some(name) = Path::new(program).file_name().and_then(|f| f.to_str())
            && self.programs.iter().any(|p| p == name)
            && !self.programs.contains(program)
        {
            chosen = name.into();
        }
        plan.argv.push(chosen);
        let mut words = self.words.iter().peekable();
        while let Some(value) = args.get(i) {
            if let Some(word) = words.peek()
                && word.matches(value, home, cwd, self.detect, plan)
            {
                plan.argv.push(value.clone());
                words.next();
                i += 1;
            } else if self.detect {
                if !value.starts_with('-') || value == "-" {
                    return Err("extra_argument");
                }
                i += self.take_flag(&args[i..], &mut plan.argv)?;
            } else {
                break;
            }
        }
        words.next().is_none().then_some(i).ok_or("no_rule")
    }

    /// For reports, arguments identifying the session come from the
    /// authenticated report. Only the *live* invocation may supply flags.
    /// Detection has no report and must match the entire live invocation.
    pub fn plan(
        &self,
        live: &[String],
        report: Option<&[String]>,
        home: &Path,
        cwd: &Path,
    ) -> Decision<Plan> {
        if self.detect != report.is_none()
            || !clean(cwd)
            || live.is_empty()
            || live.len() > 256
            || live
                .iter()
                .chain(report.into_iter().flatten())
                .any(|s| s.len() > 8192 || s.contains(char::is_control))
        {
            return Err("launch_unreadable");
        }
        let mut plan = Plan {
            argv: Vec::new(),
            paths: Vec::new(),
        };
        if !self.dirs.is_empty() {
            let dir = self
                .dirs
                .iter()
                .map(|d| expand(d, home))
                .find(|d| cwd.starts_with(d))
                .ok_or("dir_not_allowed")?;
            plan.paths.push((dir, cwd.to_owned()));
        }
        let mut args = report.unwrap_or(live);
        if self.detect {
            while args.len() > 1 && args.last().is_some_and(String::is_empty) {
                args = &args[..args.len() - 1];
            }
        }
        let end = self.command(args, home, cwd, &mut plan)?;
        if self.detect {
            if let Some(fixed) = &self.run {
                plan.argv.clone_from(fixed);
            }
        } else {
            self.choice(&live[0]).ok_or("program_differs")?;
            if self.flags.is_none() && end != args.len() {
                return Err("flags_differ");
            }
            if self.flags.is_some() {
                let mut probe = Plan {
                    argv: vec![],
                    paths: vec![],
                };
                let start = self.command(live, home, cwd, &mut probe).unwrap_or(1);
                let flags = self.options(&live[start..])?;
                // Reports may repeat saved flags, never introduce new ones.
                if end < args.len() && args[end..] != flags {
                    return Err("flags_differ");
                }
                plan.argv.extend(flags);
            }
        }
        Ok(plan)
    }
}
