// On platforms without process-backed previews, accept only complete, explicit
// ready lines. Never retain a URL or copy arbitrary text into the sidebar.
#[derive(Default)]
pub(super) struct ReadyLine {
    line: Vec<u8>,
    overflow: bool,
    pub endpoint: Option<(bool, u16)>,
}

impl ReadyLine {
    pub fn reset(&mut self) -> bool {
        self.line.clear();
        self.overflow = false;
        self.endpoint.take().is_some()
    }

    pub fn feed(&mut self, byte: u8) -> bool {
        match byte {
            b'\n' | b'\r' => {
                let ready = if self.overflow {
                    None
                } else {
                    std::str::from_utf8(&self.line).ok().and_then(parse)
                };
                self.line.clear();
                self.overflow = false;
                if let Some(server) = ready {
                    return self.endpoint.replace(server) != Some(server);
                }
            }
            3 => return self.reset(),
            _ if self.line.len() >= 512 => self.overflow = true,
            _ => {
                self.line.push(byte);
                if self.endpoint.is_some()
                    && (self.line.ends_with(b"^C")
                        || (self.line.ends_with(b"> ")
                            && (self.line.starts_with(b"PS ")
                                || self.line.get(1..3) == Some(b":\\"))))
                {
                    return self.reset();
                }
            }
        }
        false
    }
}

fn parse(line: &str) -> Option<(bool, u16)> {
    let line = line.trim_start_matches(|c: char| c.is_whitespace() || "➜→-•".contains(c));
    let (label, address) = line.split_once("http")?;
    if !matches!(
        label.trim().to_ascii_lowercase().as_str(),
        "local:"
            | "listening on"
            | "server listening on"
            | "server running at"
            | "server running on"
            | "running on"
            | "now listening on:"
            | "ready on"
            | "started server on"
            | "uvicorn running on"
            | "starting development server at"
    ) {
        return None;
    }
    let (scheme, address) = address.split_once("://")?;
    if !matches!(scheme, "" | "s") {
        return None;
    }
    let (host, port) = address
        .split_ascii_whitespace()
        .next()?
        .trim_end_matches('/')
        .rsplit_once(':')?;
    if !matches!(
        host,
        "localhost" | "127.0.0.1" | "0.0.0.0" | "[::]" | "[::1]"
    ) || !port.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let port = port.parse::<u16>().ok()?;
    (port >= 1024).then_some((scheme == "s", port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ready_origins_are_accepted() {
        assert_eq!(
            parse("  ➜  Local: http://localhost:5173/"),
            Some((false, 5173))
        );
        assert_eq!(
            parse("Now listening on: https://[::1]:7020"),
            Some((true, 7020))
        );
        assert_eq!(
            parse("Server running at http://0.0.0.0:8000"),
            Some((false, 8000))
        );
        for url in [
            "http://localhost:65536",
            "http://localhost:0",
            "http://localhost:22",
            "http://localhost:3000@evil.com",
            "http://localhost.evil:3000",
            "https://evil:3000",
            "http://localhost:3000/admin",
            "file:///tmp",
            "http://localhost:3000?key=1",
        ] {
            assert_eq!(parse(&format!("Local: {url}")), None, "{url}");
        }
        assert_eq!(parse("See http://localhost:3000"), None);
    }

    #[test]
    fn prompt_interrupt_and_command_end_clear_the_indicator() {
        for stop in ["PS C:\\work> ", "^C", "\x03", "C:\\work> "] {
            let mut line = ReadyLine::default();
            for byte in "Local: http://127.0.0.1:3000".bytes() {
                assert!(!line.feed(byte));
            }
            assert!(line.feed(b'\r'));
            assert_eq!(line.endpoint, Some((false, 3000)));
            for byte in stop.bytes() {
                line.feed(byte);
            }
            assert_eq!(line.endpoint, None);
        }
    }
}
