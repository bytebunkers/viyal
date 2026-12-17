use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IoError {
    pub message: String,
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IoError: {}", self.message)
    }
}

impl std::error::Error for IoError {}

impl From<io::Error> for IoError {
    fn from(err: io::Error) -> Self {
        Self {
            message: err.to_string(),
        }
    }
}

pub struct BufferedReader {
    inner: BufReader<File>,
}

impl BufferedReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, IoError> {
        let file = File::open(path)?;
        Ok(Self {
            inner: BufReader::new(file),
        })
    }

    pub fn read_line(&mut self) -> Result<Option<String>, IoError> {
        let mut line = String::new();
        let n = self.inner.read_line(&mut line)?;
        if n == 0 {
            Ok(None)
        } else {
            if line.ends_with('\n') {
                line.pop();
                if line.ends_with('\r') {
                    line.pop();
                }
            }
            Ok(Some(line))
        }
    }

    pub fn read_to_string(&mut self) -> Result<String, IoError> {
        let mut buf = String::new();
        self.inner.read_to_string(&mut buf)?;
        Ok(buf)
    }
}

pub struct BufferedWriter {
    inner: BufWriter<File>,
}

impl BufferedWriter {
    pub fn create(path: impl AsRef<Path>) -> Result<Self, IoError> {
        let file = File::create(path)?;
        Ok(Self {
            inner: BufWriter::new(file),
        })
    }

    pub fn append(path: impl AsRef<Path>) -> Result<Self, IoError> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            inner: BufWriter::new(file),
        })
    }

    pub fn write_str(&mut self, s: &str) -> Result<(), IoError> {
        self.inner.write_all(s.as_bytes())?;
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), IoError> {
        self.inner.flush()?;
        Ok(())
    }
}

pub fn read_all(path: impl AsRef<Path>) -> Result<String, IoError> {
    Ok(fs::read_to_string(path)?)
}

pub fn write_all(path: impl AsRef<Path>, content: &str) -> Result<(), IoError> {
    Ok(fs::write(path, content)?)
}

pub fn append_all(path: impl AsRef<Path>, content: &str) -> Result<(), IoError> {
    let mut writer = BufferedWriter::append(path)?;
    writer.write_str(content)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_buffered_io_roundtrip() {
        let tmp = std::env::temp_dir().join("viyal_runtime_io_test.txt");
        {
            let mut w = BufferedWriter::create(&tmp).unwrap();
            w.write_str("line1\nline2\n").unwrap();
            w.flush().unwrap();
        }
        append_all(&tmp, "line3\n").unwrap();

        let mut r = BufferedReader::open(&tmp).unwrap();
        assert_eq!(r.read_line().unwrap(), Some("line1".to_string()));
        assert_eq!(r.read_line().unwrap(), Some("line2".to_string()));
        assert_eq!(r.read_line().unwrap(), Some("line3".to_string()));
        assert_eq!(r.read_line().unwrap(), None);

        let _ = fs::remove_file(&tmp);
    }
}
