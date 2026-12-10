//! Web access for the OpenAI-compatible agent: a search (DuckDuckGo's HTML page) and a page fetch that turns
//! HTML into plain text. No API key needed.

use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) aipcb-studio";

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(25)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn get(url: &str) -> Result<(u16, String, String), String> {
    let resp = agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Accept", "text/html,application/xhtml+xml,text/plain,application/json;q=0.9,*/*;q=0.5")
        .call()
        .map_err(|e| format!("{url}: {e}"))?;
    let status = resp.status().as_u16();
    let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let body = resp
        .into_body()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))?;
    Ok((status, ctype, String::from_utf8_lossy(&body).into_owned()))
}

pub fn encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn entities(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        // an entity name is ASCII: look for ';' in the next 10 bytes without cutting a character in two
        let mut lim = rest.len().min(10);
        while !rest.is_char_boundary(lim) {
            lim -= 1;
        }
        let end = rest[..lim].find(';');
        let Some(end) = end else {
            o.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" | "#x27" => Some('\''),
            "nbsp" => Some(' '),
            "mu" | "micro" => Some('µ'),
            "Omega" | "ohm" => Some('Ω'),
            "deg" => Some('°'),
            "plusmn" => Some('±'),
            _ if name.starts_with("#x") || name.starts_with("#X") => u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32),
            _ if name.starts_with('#') => name[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                o.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                o.push('&');
                rest = &rest[1..];
            }
        }
    }
    o.push_str(rest);
    o
}

/// Strip tags from an HTML fragment (no block handling): for titles and snippets.
fn inline_text(h: &str) -> String {
    let mut o = String::new();
    let mut tag = false;
    for c in h.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => o.push(c),
            _ => {}
        }
    }
    entities(&o).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Readable text from a whole HTML page: drops scripts, styles and markup, keeps line breaks at block tags.
pub fn html_to_text(h: &str) -> String {
    // page chrome (menus, headers, footers) first goes too; keep it if that leaves almost nothing
    let lean = to_text(h, true);
    if lean.len() >= 300 { lean } else { to_text(h, false) }
}

fn to_text(h: &str, drop_chrome: bool) -> String {
    let lower = h.to_ascii_lowercase();
    let mut o = String::new();
    let mut i = 0;
    let bytes = h.as_bytes();
    while i < h.len() {
        if bytes[i] == b'<' {
            let close = lower[i..].find('>').map(|j| i + j + 1).unwrap_or(h.len());
            let tag = &lower[i + 1..close.saturating_sub(1).max(i + 1)];
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let chrome = drop_chrome && ["nav", "header", "footer", "aside", "menu"].contains(&name.as_str());
            if !tag.starts_with('/') && (chrome || ["script", "style", "noscript", "svg", "template", "head"].contains(&name.as_str())) {
                let end_tag = format!("</{name}");
                i = lower[close..].find(&end_tag).map(|j| close + j).unwrap_or(h.len());
                i = lower[i..].find('>').map(|j| i + j + 1).unwrap_or(h.len());
                continue;
            }
            if tag.starts_with("!--") {
                i = lower[i..].find("-->").map(|j| i + j + 3).unwrap_or(h.len());
                continue;
            }
            if ["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "table", "section", "article", "ul", "ol", "dt", "dd", "pre", "hr"].contains(&name.as_str()) {
                o.push('\n');
            } else if !tag.starts_with('/') && ["td", "th"].contains(&name.as_str()) {
                o.push_str(" | ");
            }
            i = close;
        } else {
            let next = h[i..].find('<').map(|j| i + j).unwrap_or(h.len());
            o.push_str(&h[i..next]);
            i = next;
        }
    }
    let text = entities(&o);
    let mut lines: Vec<String> = Vec::new();
    for l in text.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        let l = l.trim_matches(|c: char| c == '|' || c.is_whitespace()).to_string();
        if !l.is_empty() {
            lines.push(l);
        }
    }
    lines.dedup();
    lines.join("\n")
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let k = format!("{name}=\"");
    let i = tag.find(&k)? + k.len();
    let j = tag[i..].find('"')?;
    Some(&tag[i..i + j])
}

/// Web search. Returns numbered results: title, URL and snippet.
pub fn search(query: &str, max: usize) -> Result<String, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("query is empty".into());
    }
    let (status, _, page) = get(&format!("https://html.duckduckgo.com/html/?q={}", encode(q)))?;
    if status >= 400 {
        return Err(format!("the search service returned HTTP {status}; try again later or fetch a known page with fetch_url"));
    }
    let mut out = Vec::new();
    for block in page.split("class=\"result__a\"").skip(1) {
        let head = &block[..block.find('>').unwrap_or(0)];
        let Some(href) = attr(&format!(" {head}"), "href").map(str::to_string) else { continue };
        let href = entities(&href);
        let url = match href.find("uddg=") {
            Some(i) => decode(href[i + 5..].split('&').next().unwrap_or("")),
            None if href.starts_with("//") => format!("https:{href}"),
            None => href,
        };
        if url.contains("duckduckgo.com/y.js") {
            continue; // ads
        }
        let title_end = block.find("</a>").unwrap_or(block.len());
        let title = inline_text(&block[head.len() + 1..title_end]);
        let snippet = block
            .find("result__snippet")
            .and_then(|i| block[i..].find('>').map(|j| i + j + 1))
            .map(|s| inline_text(&block[s..block[s..].find("</a>").map(|e| s + e).unwrap_or(block.len())]))
            .unwrap_or_default();
        out.push(format!("{}. {title}\n   {url}\n   {snippet}", out.len() + 1));
        if out.len() >= max {
            break;
        }
    }
    if out.is_empty() {
        if page.contains("anomaly") || page.contains("challenge") {
            return Err("the search service asked for a human check; wait a minute or fetch a known page with fetch_url".into());
        }
        return Ok(format!("No results for {q:?}. Try fewer or different words."));
    }
    Ok(format!("Results for {q:?} (open one with fetch_url):\n{}", out.join("\n")))
}

/// Fetch a URL and return readable text (HTML is converted; JSON and text are returned as is).
pub fn fetch(url: &str, offset: usize, max_chars: usize) -> Result<String, String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Only http:// and https:// URLs can be fetched".into());
    }
    let host = url.split("://").nth(1).unwrap_or("").split(['/', ':', '?']).next().unwrap_or("").to_lowercase();
    if host == "localhost" || host.starts_with("127.") || host.starts_with("10.") || host.starts_with("192.168.") || host == "[::1]" || host.ends_with(".local") {
        return Err("Local network addresses can't be fetched".into());
    }
    let (status, ctype, body) = get(url)?;
    if ctype.contains("application/pdf") || body.starts_with("%PDF") {
        return Err(format!("{url} is a PDF, which can't be read here. Look for an HTML page with the same data (the part's product page, or a search result snippet)."));
    }
    let text = if ctype.contains("html") || body.trim_start().starts_with('<') { html_to_text(&body) } else { body };
    let total = text.len();
    let mut start = offset.min(total);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut part = text[start..].to_string();
    if part.len() > max_chars {
        let mut i = max_chars;
        while !part.is_char_boundary(i) {
            i -= 1;
        }
        part.truncate(i);
        part.push_str(&format!("\n… ({} more characters: fetch again with offset {})", total - start - i, start + i));
    }
    let from = if start > 0 { format!(", from character {start} of {total}") } else { String::new() };
    Ok(format!("{url} (HTTP {status}{from})\n{part}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_becomes_text() {
        let h = "<html><head><title>x</title><style>p{}</style></head><body><h1>Title &amp; more</h1><script>var a=1;</script><p>Line one</p><table><tr><td>A</td><td>10&nbsp;k&Omega;</td></tr></table><!-- c --></body></html>";
        assert_eq!(html_to_text(h), "Title & more\nLine one\nA | 10 kΩ");
    }

    #[test]
    fn url_codec() {
        assert_eq!(decode("https%3A%2F%2Fa.com%2Fp%2Dq"), "https://a.com/p-q");
        assert_eq!(encode("AMS1117 3.3&x"), "AMS1117+3.3%26x");
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn entities_next_to_multibyte_text() {
        // a search snippet had "& " followed by "•" within 10 bytes: the entity scan cut the bullet in two
        assert_eq!(super::entities("R & D •••• x"), "R & D •••• x");
        assert_eq!(super::entities("a&amp;b&deg;•"), "a&b°•");
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn live_search_and_fetch() {
        let r = super::search("AMS1117-3.3 LCSC", 5).unwrap();
        println!("{r}");
        assert!(r.contains("http"));
        let p = super::fetch("https://www.lcsc.com/product-detail/C6186.html", 0, 1500).unwrap();
        println!("{p}");
    }
}

