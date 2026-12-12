use crate::model::{LineOutcome, Source};

pub mod agy;
pub mod claude;
pub mod codex;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("bad json: {0}")]
    BadJson(String),
    #[error("missing timestamp")]
    MissingTimestamp,
    #[error("{0:?} does not support line-based log parsing")]
    UnsupportedSource(Source),
}

pub trait LogParser {
    fn parse_line(&mut self, line: &str, byte_offset: u64) -> Result<LineOutcome, ParseError>;
    fn seed_model(&mut self, model: &str);
    fn seed_last_ts(&mut self, _ts_ms: i64) {}
}

struct UnsupportedParser(Source);

impl LogParser for UnsupportedParser {
    fn parse_line(&mut self, _line: &str, _byte_offset: u64) -> Result<LineOutcome, ParseError> {
        Err(ParseError::UnsupportedSource(self.0.clone()))
    }

    fn seed_model(&mut self, _model: &str) {}
}

/// OpenCode uses SQLite. Its parser returns [`ParseError::UnsupportedSource`] on every line.
pub fn parser_for(source: Source) -> Box<dyn LogParser> {
    match source {
        Source::Codex => Box::new(codex::CodexParser::default()),
        Source::Claude => Box::new(claude::ClaudeParser::default()),
        Source::Agy => Box::new(agy::AgyParser::default()),
        Source::OpenCode => Box::new(UnsupportedParser(source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_rejects_line_parsing_even_after_seeding() {
        let mut parser = parser_for(Source::OpenCode);
        parser.seed_model("model");
        parser.seed_last_ts(42);
        assert!(matches!(
            parser.parse_line("{}", 12),
            Err(ParseError::UnsupportedSource(Source::OpenCode))
        ));
    }
}
