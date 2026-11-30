//! Prism(Qt QSettings) INI 파일 편집.
//!
//! Prism 11 은 `instance.cfg`, `prismlauncher.cfg` 를 `QSettings::IniFormat` 으로 읽고 쓴다.
//! - 섹션 없는 키는 `[General]` 에 들어간다.
//! - `ConfigVersion` 이 없으면 구형식(단순 key=value)으로 해석되므로, 새 파일에는 항상 `ConfigVersion=1.3` 을 넣는다.
//! - 값에 `,` 가 있으면 리스트, `;` 는 주석으로 해석되므로 문자열은 따옴표로 감싼다.
//!
//! 유저/Prism 이 쓴 다른 키와 섹션은 그대로 보존한다.

const CONFIG_VERSION: &str = "1.3";

pub struct Ini {
    lines: Vec<String>,
}

fn section_of(line: &str) -> Option<&str> {
    let t = line.trim();
    t.strip_prefix('[')?.strip_suffix(']')
}

fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    Some(t.split_once('=')?.0.trim())
}

/// QSettings 형식으로 값을 쓴다. 영문/숫자로만 된 값은 그대로, 나머지는 따옴표로 감싼다.
pub fn encode(v: &str) -> String {
    if !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        v.to_string()
    } else {
        format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

pub fn decode(raw: &str) -> String {
    let t = raw.trim();
    match t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        Some(inner) => {
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some(o) => out.push(o),
                        None => {}
                    }
                } else {
                    out.push(c);
                }
            }
            out
        }
        None => t.to_string(),
    }
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut ini = Ini {
            lines: text.lines().map(String::from).collect(),
        };
        // 구형식(섹션/ConfigVersion 없음): 값을 해석해 새 형식으로 다시 쓴다.
        if ini.get("ConfigVersion").is_none() && !ini.lines.iter().any(|l| section_of(l).is_some())
        {
            let pairs: Vec<(String, String)> = ini
                .lines
                .iter()
                .filter_map(|l| {
                    let (k, v) = l.split_once('=')?;
                    key_of(l)?;
                    Some((k.trim().to_string(), v.trim().to_string()))
                })
                .collect();
            ini.lines = vec!["[General]".into()];
            for (k, v) in pairs {
                ini.set(&k, &v);
            }
        }
        if ini.get("ConfigVersion").is_none() {
            ini.set("ConfigVersion", CONFIG_VERSION);
        }
        ini
    }

    /// [General] 영역의 줄 범위 (섹션 헤더 다음 줄부터 다음 섹션 전까지)
    fn general_range(&self) -> Option<(usize, usize)> {
        let start = self
            .lines
            .iter()
            .position(|l| section_of(l) == Some("General"))?
            + 1;
        let end = self.lines[start..]
            .iter()
            .position(|l| section_of(l).is_some())
            .map(|i| start + i)
            .unwrap_or(self.lines.len());
        Some((start, end))
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let (s, e) = self.general_range()?;
        self.lines[s..e]
            .iter()
            .find(|l| key_of(l) == Some(key))
            .map(|l| decode(l.split_once('=').unwrap().1))
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key}={}", encode(value));
        let (s, e) = match self.general_range() {
            Some(r) => r,
            None => {
                self.lines.insert(0, "[General]".into());
                (1, 1)
            }
        };
        match self.lines[s..e].iter().position(|l| key_of(l) == Some(key)) {
            Some(i) => self.lines[s + i] = line,
            None => {
                // 섹션 끝의 빈 줄 앞에 넣는다
                let mut at = e;
                while at > s && self.lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                self.lines.insert(at, line);
            }
        }
    }

    pub fn to_text(&self) -> String {
        self.lines.join("\n") + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_file_gets_general_and_version() {
        let mut ini = Ini::parse("");
        ini.set("name", "메인, 서버; \"베타\"");
        ini.set("MaxMemAlloc", "8192");
        assert_eq!(
            ini.to_text(),
            "[General]\nConfigVersion=1.3\nname=\"메인, 서버; \\\"베타\\\"\"\nMaxMemAlloc=8192\n"
        );
        assert_eq!(
            Ini::parse(&ini.to_text()).get("name").unwrap(),
            "메인, 서버; \"베타\""
        );
    }

    #[test]
    fn preserves_other_sections_and_keys() {
        let text = "[General]\nConfigVersion=1.3\nname=old\nJvmArgs=-Xss2M\n\n[UI]\nfoo=bar\n";
        let mut ini = Ini::parse(text);
        ini.set("name", "new");
        ini.set("OverrideMemory", "true");
        assert_eq!(
            ini.to_text(),
            "[General]\nConfigVersion=1.3\nname=new\nJvmArgs=-Xss2M\nOverrideMemory=true\n\n[UI]\nfoo=bar\n"
        );
    }

    #[test]
    fn migrates_old_format() {
        let ini = Ini::parse("InstanceType=OneSix\nname=main\n");
        assert_eq!(
            ini.to_text(),
            "[General]\nInstanceType=OneSix\nname=main\nConfigVersion=1.3\n"
        );
    }
}
