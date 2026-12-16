//! 텍스트 일부를 원본 HTML 에서 인라인 태그로 감싸기.
//!
//! 페이지에서 드래그로 고른 텍스트는 DOM 텍스트 노드 하나 안의 범위다. 원본 파일에서 그 노드에
//! 해당하는 텍스트 구간(태그 사이의 글자)을 찾아 `<span data-feedback-anchor="키">…</span>` 를
//! 끼워 넣는다. 들여쓰기·서식은 건드리지 않고 태그 두 개만 더한다.
//!
//! 찾는 방법: 원본을 훑어 태그·주석·`<script>`/`<style>` 내용을 뺀 텍스트 구간을 모으고, 문자 참조를
//! 풀고 줄바꿈을 DOM 처럼 바꾼 값이 페이지의 노드 값과 같은 구간 가운데 `ordinal` 번째를 고른다.
//! 페이지 스크립트가 만든 텍스트처럼 원본에 없는 노드는 찾지 못하고 오류를 돌려준다(파일은 그대로).

use serde::Deserialize;

/// 페이지가 보내는 감싸기 요청.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WrapSpec {
    /// 선택이 들어 있는 텍스트 노드의 값(감싸기 전).
    pub node_text: String,
    /// 문서 순서에서 값이 같은 텍스트 노드 가운데 몇 번째인지(0부터).
    pub ordinal: usize,
    /// 노드 값 안의 선택 시작·끝(UTF-16 단위, JS 의 `Range` 오프셋).
    pub start: usize,
    pub end: usize,
    /// 새 영역의 `data-feedback-anchor` 키.
    pub key: String,
}

/// 원본의 텍스트 구간 하나: DOM 에서 보이는 값과, 그 값의 글자마다 원본 바이트 범위.
struct TextRun {
    text: String,
    /// `text` 의 글자마다 (원본 시작, 원본 끝) 바이트.
    spans: Vec<(usize, usize)>,
}

/// 키는 속성값에 그대로 쓰므로 글자를 제한한다.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `source` 에서 `spec` 이 가리키는 텍스트를 span 으로 감싼 새 원본을 돌려준다.
pub fn wrap_text(source: &str, spec: &WrapSpec) -> Result<String, String> {
    if !valid_key(&spec.key) {
        return Err(format!("영역 키 `{}` 를 쓸 수 없음", spec.key));
    }
    if spec.start >= spec.end {
        return Err("선택한 텍스트가 비어 있음".to_string());
    }
    if source.contains(&format!("data-feedback-anchor=\"{}\"", spec.key)) {
        return Err(format!("영역 키 `{}` 가 이미 문서에 있음", spec.key));
    }
    let run = text_runs(source)
        .into_iter()
        .filter(|r| r.text == spec.node_text)
        .nth(spec.ordinal)
        .ok_or_else(|| {
            "선택한 텍스트를 원본 HTML 에서 찾지 못함(스크립트가 만든 내용일 수 있음)".to_string()
        })?;
    let (first, last) = char_range(&run.text, spec.start, spec.end)
        .ok_or_else(|| "선택 범위가 텍스트를 벗어나거나 글자 중간에 걸림".to_string())?;
    let from = run.spans[first].0;
    let to = run.spans[last].1;
    let open = format!("<span data-feedback-anchor=\"{}\">", spec.key);
    let mut out = String::with_capacity(source.len() + open.len() + 7);
    out.push_str(&source[..from]);
    out.push_str(&open);
    out.push_str(&source[from..to]);
    out.push_str("</span>");
    out.push_str(&source[to..]);
    Ok(out)
}

/// 이 모듈이 만든 영역 키인지(`wrap_text` 로 넣은 span 만 걷어낸다).
pub fn is_region_key(key: &str) -> bool {
    key.starts_with("hr-") && valid_key(key)
}

/// `wrap_text` 가 넣은 `<span data-feedback-anchor="키">…</span>` 를 풀어 원래 텍스트로 되돌린다.
/// 여는 태그가 넣은 모양 그대로이고 닫는 태그까지 사이에 다른 태그가 없을 때만 푼다(사람이 고친
/// 영역은 건드리지 않음). 돌려주는 값: (새 원본, 푼 키 목록).
pub fn unwrap_regions(source: &str, keys: &[String]) -> (String, Vec<String>) {
    let mut out = source.to_string();
    let mut removed = Vec::new();
    for key in keys.iter().filter(|k| is_region_key(k)) {
        let open = format!("<span data-feedback-anchor=\"{key}\">");
        let Some(at) = out.find(&open) else { continue };
        let inner_start = at + open.len();
        let Some(close) = out[inner_start..].find("</span>") else {
            continue;
        };
        if out[inner_start..inner_start + close].contains('<') {
            continue;
        }
        let inner = out[inner_start..inner_start + close].to_string();
        out.replace_range(at..inner_start + close + "</span>".len(), &inner);
        removed.push(key.clone());
    }
    (out, removed)
}

/// UTF-16 범위 [start, end) 를 글자 번호 [first, last] 로 바꾼다. 범위가 서로게이트 쌍 중간에
/// 걸리거나 텍스트를 벗어나면 `None`.
fn char_range(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let mut unit = 0;
    let mut first = None;
    let mut last = None;
    for (i, c) in text.chars().enumerate() {
        if unit == start {
            first = Some(i);
        }
        unit += c.len_utf16();
        if unit == end {
            last = Some(i);
            break;
        }
        if unit > end {
            return None;
        }
    }
    Some((first?, last?))
}

/// 원본의 텍스트 구간을 문서 순서로 모은다.
fn text_runs(source: &str) -> Vec<TextRun> {
    let bytes = source.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;
    let mut text_start = 0;
    // 바로 앞 시작 태그가 `<pre>`·`<listing>`·`<textarea>` 이면 파서는 내용 첫 줄바꿈을 버린다.
    let mut drop_newline = false;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &source[i..];
        let markup_end = if rest.starts_with("<!--") {
            Some(rest.find("-->").map_or(bytes.len(), |e| i + e + 3))
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            Some(rest.find('>').map_or(bytes.len(), |e| i + e + 1))
        } else if let Some((end, name, closing)) = tag_at(source, i) {
            push_run(&mut runs, source, text_start, i, drop_newline);
            drop_newline = !closing && matches!(name.as_str(), "pre" | "listing" | "textarea");
            let mut next = end;
            if !closing && is_skipped_content(&name) {
                next = find_end_tag(source, end, &name);
                drop_newline = false;
            }
            i = next;
            text_start = next;
            continue;
        } else {
            None
        };
        match markup_end {
            Some(end) => {
                push_run(&mut runs, source, text_start, i, drop_newline);
                drop_newline = false;
                i = end;
                text_start = end;
            }
            None => i += 1, // 태그가 아닌 `<` 는 글자다.
        }
    }
    push_run(&mut runs, source, text_start, bytes.len(), drop_newline);
    runs
}

/// 내용을 텍스트 구간으로 보지 않는 요소: 스크립트·스타일과, 범위를 감쌀 수 없는 요소.
fn is_skipped_content(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "textarea"
            | "title"
            | "xmp"
            | "noscript"
            | "iframe"
            | "noembed"
            | "noframes"
            | "template"
    )
}

/// `i` 의 `<` 가 태그면 (태그 다음 위치, 소문자 이름, 닫는 태그 여부).
fn tag_at(source: &str, i: usize) -> Option<(usize, String, bool)> {
    let bytes = source.as_bytes();
    let mut j = i + 1;
    let closing = bytes.get(j) == Some(&b'/');
    if closing {
        j += 1;
    }
    if !bytes.get(j)?.is_ascii_alphabetic() {
        return None;
    }
    let name_start = j;
    while j < bytes.len()
        && !matches!(
            bytes[j],
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>'
        )
    {
        j += 1;
    }
    let name = source[name_start..j].to_ascii_lowercase();
    // 속성값 따옴표 안의 `>` 는 건너뛴다.
    let mut quote = None;
    while j < bytes.len() {
        let b = bytes[j];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some((j + 1, name, closing)),
            None => {}
        }
        j += 1;
    }
    Some((bytes.len(), name, closing))
}

/// `from` 부터 `</name` 닫는 태그 다음 위치. 없으면 끝.
fn find_end_tag(source: &str, from: usize, name: &str) -> usize {
    let lower = source[from..].to_ascii_lowercase();
    let needle = format!("</{name}");
    let mut k = 0;
    while let Some(p) = lower[k..].find(&needle) {
        let at = from + k + p;
        let after = source.as_bytes().get(at + needle.len()).copied();
        if matches!(
            after,
            None | Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/')
        ) {
            return tag_at(source, at).map_or(source.len(), |(end, _, _)| end);
        }
        k += p + needle.len();
    }
    source.len()
}

/// 원본 [from, to) 를 DOM 값으로 바꿔 구간으로 넣는다(빈 구간은 버림).
fn push_run(runs: &mut Vec<TextRun>, source: &str, from: usize, to: usize, drop_newline: bool) {
    if from >= to {
        return;
    }
    let mut text = String::new();
    let mut spans = Vec::new();
    let raw = &source[from..to];
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        let (c, len) = if rest.starts_with("\r\n") {
            ('\n', 2)
        } else if rest.starts_with('\r') {
            ('\n', 1)
        } else if rest.starts_with('&') {
            decode_reference(rest).unwrap_or(('&', 1))
        } else {
            let c = rest.chars().next().expect("남은 글자");
            (c, c.len_utf8())
        };
        text.push(c);
        spans.push((from + i, from + i + len));
        i += len;
    }
    if drop_newline && text.starts_with('\n') {
        text.remove(0);
        spans.remove(0);
    }
    if !text.is_empty() {
        runs.push(TextRun { text, spans });
    }
}

/// `&…;` 문자 참조를 풀어 (글자, 원본 길이). 모르는 이름이면 `None`(그대로 글자로 둔다).
fn decode_reference(rest: &str) -> Option<(char, usize)> {
    let end = rest[1..].find(';')? + 1;
    if end > 32 {
        return None;
    }
    let body = &rest[1..end];
    let c = if let Some(num) = body.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        char::from_u32(code)?
    } else {
        match body {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => '\u{a0}',
            "middot" => '·',
            "hellip" => '…',
            "mdash" => '—',
            "ndash" => '–',
            "copy" => '©',
            "reg" => '®',
            "trade" => '™',
            "times" => '×',
            "rarr" => '→',
            "larr" => '←',
            "lsquo" => '‘',
            "rsquo" => '’',
            "ldquo" => '“',
            "rdquo" => '”',
            _ => return None,
        }
    };
    Some((c, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(node_text: &str, ordinal: usize, start: usize, end: usize) -> WrapSpec {
        WrapSpec {
            node_text: node_text.into(),
            ordinal,
            start,
            end,
            key: "hr-t1".into(),
        }
    }

    #[test]
    fn wraps_part_of_a_text_node_and_keeps_the_rest() {
        let src = "<ul>\n  <li>두 번째 항목: 설정 파일 위치</li>\n</ul>";
        let node = "두 번째 항목: 설정 파일 위치";
        let start = "두 번째 항목: ".encode_utf16().count();
        let end = start + "설정 파일".encode_utf16().count();
        let out = wrap_text(src, &spec(node, 0, start, end)).unwrap();
        assert_eq!(
            out,
            "<ul>\n  <li>두 번째 항목: <span data-feedback-anchor=\"hr-t1\">설정 파일</span> 위치</li>\n</ul>"
        );
    }

    #[test]
    fn picks_the_nth_identical_text_node() {
        let src = "<p>같은 말</p><p>같은 말</p>";
        let out = wrap_text(src, &spec("같은 말", 1, 0, 2)).unwrap();
        assert_eq!(
            out,
            "<p>같은 말</p><p><span data-feedback-anchor=\"hr-t1\">같은</span> 말</p>"
        );
        assert!(wrap_text(src, &spec("같은 말", 2, 0, 2)).is_err());
    }

    #[test]
    fn maps_character_references_and_line_endings_back_to_the_source() {
        let src = "<p>A &amp; B&#33;\r\nC &lt;tag&gt;</p>";
        // DOM 값: "A & B!\nC <tag>"
        let node = "A & B!\nC <tag>";
        let out = wrap_text(src, &spec(node, 0, 2, 6)).unwrap();
        assert_eq!(
            out,
            "<p>A <span data-feedback-anchor=\"hr-t1\">&amp; B&#33;</span>\r\nC &lt;tag&gt;</p>"
        );
        let out = wrap_text(src, &spec(node, 0, 9, 14)).unwrap();
        assert_eq!(
            out,
            "<p>A &amp; B&#33;\r\nC <span data-feedback-anchor=\"hr-t1\">&lt;tag&gt;</span></p>"
        );
    }

    #[test]
    fn ignores_comments_scripts_styles_and_attribute_values() {
        let src = "<!-- 항목 --><script>var s = '<p>항목</p>';</script><style>p{}</style>\
                   <a title=\"항목 > 이름\">항목</a>";
        let out = wrap_text(src, &spec("항목", 0, 0, 2)).unwrap();
        assert!(out.ends_with(
            "<a title=\"항목 > 이름\"><span data-feedback-anchor=\"hr-t1\">항목</span></a>"
        ));
        assert!(wrap_text(src, &spec("항목", 1, 0, 2)).is_err());
    }

    #[test]
    fn drops_the_leading_newline_of_pre_like_the_parser() {
        let src = "<pre>\nfirst line\nsecond</pre>";
        let out = wrap_text(src, &spec("first line\nsecond", 0, 0, 5)).unwrap();
        assert_eq!(
            out,
            "<pre>\n<span data-feedback-anchor=\"hr-t1\">first</span> line\nsecond</pre>"
        );
    }

    #[test]
    fn counts_utf16_offsets_like_javascript() {
        let src = "<p>a😀b</p>";
        // 😀 는 UTF-16 두 단위.
        let out = wrap_text(src, &spec("a😀b", 0, 1, 3)).unwrap();
        assert_eq!(
            out,
            "<p>a<span data-feedback-anchor=\"hr-t1\">😀</span>b</p>"
        );
        assert!(wrap_text(src, &spec("a😀b", 0, 1, 2)).is_err());
    }

    #[test]
    fn unwrap_restores_the_original_text_only_for_untouched_regions() {
        let src = "<p>두 번째 항목: 설정 파일 위치</p>";
        let node = "두 번째 항목: 설정 파일 위치";
        let start = "두 번째 항목: ".encode_utf16().count();
        let wrapped = wrap_text(src, &spec(node, 0, start, start + 5)).unwrap();
        let (back, removed) = unwrap_regions(&wrapped, &["hr-t1".into(), "hr-none".into()]);
        assert_eq!(back, src);
        assert_eq!(removed, vec!["hr-t1".to_string()]);
        // 사람이 안에 태그를 더했거나, 이 모듈이 만든 키가 아니면 그대로 둔다.
        let edited = "<p><span data-feedback-anchor=\"hr-t1\">설정 <b>파일</b></span></p>";
        assert_eq!(unwrap_regions(edited, &["hr-t1".into()]).0, edited);
        let theirs = "<p><span data-feedback-anchor=\"card-A\">A</span></p>";
        assert_eq!(unwrap_regions(theirs, &["card-A".into()]).0, theirs);
    }

    #[test]
    fn rejects_bad_keys_empty_ranges_and_reused_keys() {
        let src = "<p>text</p>";
        let mut s = spec("text", 0, 0, 2);
        s.key = "a\"b".into();
        assert!(wrap_text(src, &s).is_err());
        assert!(wrap_text(src, &spec("text", 0, 2, 2)).is_err());
        let used = "<p data-feedback-anchor=\"hr-t1\">text</p>";
        assert!(wrap_text(used, &spec("text", 0, 0, 2)).is_err());
    }
}
