use crate::{normalize_domain, RuleError};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::{
    hash::{Hash, Hasher},
    sync::LazyLock,
};

// Counted repetitions are the only commas needed in a hostname pattern.
static REPEAT_RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[0-9]+,[0-9]*\}").expect("valid repetition syntax"));

/// A validated domain pattern. Only the editable spelling goes on disk and
/// over IPC. Revalidate it on load before passing anything to Mihomo.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "String")]
pub struct SitePattern {
    value: String,
    compiled: Regex,
}

impl Serialize for SitePattern {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.value)
    }
}

impl PartialEq for SitePattern {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for SitePattern {}

impl Hash for SitePattern {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl SitePattern {
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    #[must_use]
    pub fn expression(&self) -> &str {
        self.compiled.as_str()
    }

    #[must_use]
    pub fn matches(&self, domain: &str) -> bool {
        !domain.is_empty() && self.compiled.is_match(domain)
    }
}

fn invalid_pattern() -> RuleError {
    RuleError::InvalidRule("invalid or unsupported domain pattern".into())
}

impl TryFrom<String> for SitePattern {
    type Error = RuleError;

    fn try_from(input: String) -> Result<Self, RuleError> {
        let (value, expression) = if let Some(suffix) = input.strip_prefix("*.") {
            // Validate a synthetic child to allow a single label such as
            // *.top without weakening the public-suffix check for bare pins.
            let domain = normalize_domain(&format!("x.{suffix}"))?;
            let suffix = domain.strip_prefix("x.").ok_or_else(invalid_pattern)?;
            if suffix
                .split('.')
                .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err(invalid_pattern());
            }
            (
                format!("*.{suffix}"),
                format!(r"^.+\.{}$", regex::escape(suffix)),
            )
        } else {
            let expression = input.strip_prefix("regex:").ok_or_else(invalid_pattern)?;
            let expression = expression.strip_prefix("(?i)").unwrap_or(expression);
            // Keep escapes intact and only permit commas in repetition ranges.
            // Avoid repeating a variable-length group in the backtracking engine.
            if expression.len() > 512
                || !expression.bytes().all(|b| b.is_ascii_graphic())
                || expression.contains(['/', '@', '#'])
                || REPEAT_RANGE.replace_all(expression, "").contains(',')
                || repeats_complex_group(expression)
                || expression.replace("(?:", "").contains("(?")
                || ["&&", "~~", "--", "[[", r"\x{", r"\u{", r"\p", r"\P"]
                    .iter()
                    .any(|token| expression.contains(token))
            {
                return Err(invalid_pattern());
            }
            (format!("regex:{expression}"), expression.to_owned())
        };
        let compiled = RegexBuilder::new(&expression)
            .case_insensitive(true)
            .size_limit(1 << 20)
            .build()
            .map_err(|_| invalid_pattern())?;
        // Mihomo can pass an empty rule host for IP-only connections.
        if compiled.is_match("") {
            return Err(invalid_pattern());
        }
        Ok(Self { value, compiled })
    }
}

fn repeats_complex_group(expression: &str) -> bool {
    let mut groups = Vec::new();
    let mut class = false;
    let mut chars = expression.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => class = true,
            ']' => class = false,
            _ if class => {}
            '(' => groups.push(false),
            ')' => {
                if groups.pop() == Some(true) && matches!(chars.peek(), Some('*' | '+' | '{')) {
                    return true;
                }
                if let Some(parent) = groups.last_mut() {
                    *parent = true;
                }
            }
            '?' if chars.peek() == Some(&':') => {}
            '*' | '+' | '?' | '{' | '|' => {
                if let Some(group) = groups.last_mut() {
                    *group = true;
                }
            }
            _ => {}
        }
    }
    false
}
