use anyhow::Context;
use anyhow::Result;
use serde::Serialize;
use std::io::ErrorKind;
use std::io::Write;

pub fn print_json<T: Serialize>(value: &T) -> Result<()> {
    print_line(&serde_json::to_string_pretty(value)?)
}

/// Prints a line to stdout. A reader that has stopped reading is not an error.
pub fn print_line(line: &str) -> Result<()> {
    write_line(&mut std::io::stdout().lock(), line)
}

fn write_line(out: &mut impl Write, line: &str) -> Result<()> {
    match writeln!(out, "{line}").and_then(|()| out.flush()) {
        Err(err) if err.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result.context("failed to write output"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    struct FailingWriter(ErrorKind);

    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(self.0.into())
        }
    }

    #[test]
    fn writes_the_line_with_a_newline() {
        let mut out = Vec::new();
        write_line(&mut out, "text").unwrap();
        assert_eq!(out, b"text\n");
    }

    #[test]
    fn broken_pipe_is_success() {
        write_line(&mut FailingWriter(ErrorKind::BrokenPipe), "text").unwrap();
    }

    #[test]
    fn other_write_errors_are_returned() {
        let error = write_line(&mut FailingWriter(ErrorKind::StorageFull), "text").unwrap_err();
        let source = error.downcast_ref::<io::Error>().unwrap();
        assert_eq!(source.kind(), ErrorKind::StorageFull);
    }
}
