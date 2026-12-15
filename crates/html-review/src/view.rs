//! 뷰 어댑터가 `downcast_ref` 로 읽는 불변 상태.

use crate::{model::AnchorStatus, store::StoreKind, Comment};
use std::path::PathBuf;

/// 표면 `main` 의 상태 타입(`SurfaceSpec.state_type`).
#[derive(Clone, Debug, Default)]
pub struct HtmlReviewViewState {
    /// 바뀔 때마다 증가한다. 어댑터가 다시 그릴지 판단할 때 쓴다.
    pub revision: u64,
    /// 파일을 읽는 중.
    pub loading: bool,
    pub document: Option<DocumentView>,
    /// 필터·검색을 거친 표시 행. 대상 요소의 문서(DOM) 순서, 같은 요소는 작성 시각 순, 대상 요소
    /// 없음·확인 전은 맨 아래(작성 시각 순).
    pub comments: Vec<CommentRow>,
    /// 대상 요소를 찾지 못한 댓글 수(필터·검색 전).
    pub missing_count: usize,
    /// 전체 댓글 수와 대상 요소 있음(숨김 포함) 수(필터·검색 전).
    pub total_count: usize,
    pub present_count: usize,
    /// 목록 필터(세션 상태).
    pub filter: CommentFilter,
    /// 검색어(세션 상태). 비어 있으면 검색하지 않는다.
    pub search: String,
    /// 설정 `showDomTree`: 사이드바에 DOM 트리를 보인다.
    pub show_dom_tree: bool,
    /// 모듈이 바꾼 댓글(사이드바의 해결·삭제)을 페이지에 다시 넣어야 할 때 증가한다.
    pub records_sync: u64,
    pub selected: Option<String>,
    /// 마지막 오류(열기·저장·명령).
    pub error: Option<String>,
    /// 설정 `showMissingTargets`.
    pub show_missing_targets: bool,
    /// 페이지가 주석(새 댓글) 모드인지. 페이지 보고로만 바뀐다(Esc 로 끝나도 반영).
    pub annotating: bool,
    /// 페이지의 핀을 보일지. 어댑터는 값이 바뀌면 페이지에 적용하고, 문서를 열 때 초기값으로 넘긴다.
    pub markers_visible: bool,
    /// 마지막 페이지 조작 요청. 어댑터는 `seq` 가 바뀔 때 한 번 실행한다.
    pub page_request: Option<PageRequest>,
    /// 작업 폴더(좌측 사이드바). 고르지 않았으면 `None`.
    pub folder: Option<FolderView>,
    /// 사이드바 너비·접힘과 목록/트리 비율. 기록을 읽기 전이나 기록이 없으면 `None`(어댑터 기본값).
    pub layout: Option<crate::PaneLayout>,
}

/// 작업 폴더와 그 안의 HTML 파일 목록.
#[derive(Clone, Debug, Default)]
pub struct FolderView {
    /// 고른 폴더(정규화 경로).
    pub path: PathBuf,
    /// 상대 경로 순. 스캔 전이면 비어 있다.
    pub files: Vec<FolderFile>,
    /// 스캔 중(처음 스캔이거나 새로고침).
    pub scanning: bool,
    /// 파일·깊이 상한에 걸려 일부만 보인다.
    pub truncated: bool,
    /// 마지막 스캔 오류.
    pub error: Option<String>,
}

/// 폴더 안 HTML 파일 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderFile {
    pub path: PathBuf,
    /// 폴더 기준 상대 경로(`/` 구분).
    pub relative: String,
    pub comments: usize,
    pub missing: usize,
    /// 지금 가운데에 열린 문서.
    pub open: bool,
    /// 댓글 저장 파일을 읽지 못함.
    pub unreadable: bool,
}

/// 페이지에서 한 번 실행할 조작.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    /// 모듈 안에서 증가하는 번호. 같은 요청을 두 번 실행하지 않게 한다.
    pub seq: u64,
    pub kind: PageRequestKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageRequestKind {
    StartAnnotation,
    CancelAnnotation,
}

/// 열린 문서.
#[derive(Clone, Debug)]
pub struct DocumentView {
    /// 정규화 경로.
    pub path: PathBuf,
    /// 문서를 열 때마다 새로 발급하는 토큰. 페이지가 보내는 명령에 붙어 다른 문서의 늦은 명령을
    /// 거른다. 어댑터는 토큰이 바뀌면 웹뷰를 다시 읽는다.
    pub token: u64,
    pub content_hash: String,
    pub store_kind: StoreKind,
    pub store_location: PathBuf,
    /// 페이지 주입용 원본 레코드(SitePing `FeedbackRecord` 형태).
    pub records: Vec<Comment>,
}

/// 목록 필터.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentFilter {
    #[default]
    All,
    /// 대상 요소 있음(숨김 포함).
    Present,
    /// 대상 요소 없음.
    Missing,
}

impl CommentFilter {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "all" => Some(Self::All),
            "present" => Some(Self::Present),
            "missing" => Some(Self::Missing),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Present => "present",
            Self::Missing => "missing",
        }
    }
    fn accepts(self, status: AnchorStatus) -> bool {
        match self {
            Self::All => true,
            Self::Present => matches!(status, AnchorStatus::Present | AnchorStatus::Hidden),
            Self::Missing => status == AnchorStatus::Missing,
        }
    }
}

/// 페이지가 보고한 대상 요소의 문서 순서(같은 요소면 같은 값).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct DocumentOrder {
    pub id: String,
    pub index: u64,
}

/// 댓글 목록 행을 만든다: 필터 → 검색 → 정렬.
pub fn list_rows(
    comments: &[Comment],
    order: &[DocumentOrder],
    filter: CommentFilter,
    search: &str,
    show_missing: bool,
) -> Vec<CommentRow> {
    let needle = search.trim().to_lowercase();
    let mut rows: Vec<(Option<u64>, CommentRow)> = comments
        .iter()
        .filter(|c| filter.accepts(c.anchor_status()))
        .filter_map(|c| {
            let mut row = CommentRow::from_comment(c, show_missing);
            if !needle.is_empty() {
                row.matched = matches(c, &row, &needle);
                if row.matched.is_empty() {
                    return None;
                }
            }
            // 대상 요소가 지금 없으면 순서도 없다(맨 아래).
            let index = (c.anchor_status() != AnchorStatus::Missing)
                .then(|| order.iter().find(|o| o.id == c.id).map(|o| o.index))
                .flatten();
            Some((index, row))
        })
        .collect();
    rows.sort_by(|(ia, a), (ib, b)| match (ia, ib) {
        (Some(x), Some(y)) => x.cmp(y).then_with(|| a.created_at.cmp(&b.created_at)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.created_at.cmp(&b.created_at),
    });
    rows.into_iter().map(|(_, r)| r).collect()
}

/// 검색어가 일치한 곳: 본문, 답글, 대상(태그·앵커 키·텍스트 일부).
fn matches(c: &Comment, row: &CommentRow, needle: &str) -> Vec<&'static str> {
    let mut hit = Vec::new();
    if c.message.to_lowercase().contains(needle) {
        hit.push("본문");
    }
    if c.replies
        .iter()
        .flatten()
        .any(|r| r.body.to_lowercase().contains(needle))
    {
        hit.push("답글");
    }
    if row.target.to_lowercase().contains(needle) {
        hit.push("대상");
    }
    hit
}

/// 목록의 한 행.
#[derive(Clone, Debug)]
pub struct CommentRow {
    pub id: String,
    pub message: String,
    pub status: String,
    pub author: String,
    pub created_at: String,
    pub reply_count: usize,
    /// 대상 요소 요약(앵커 키, 태그, 텍스트 일부).
    pub target: String,
    pub anchor_status: AnchorStatus,
    pub anchor_checked_at: Option<String>,
    /// 목록에 "대상 요소 없음" 으로 표시할지(`showMissingTargets` 반영).
    pub target_missing: bool,
    /// 검색어가 일치한 곳(검색 중일 때만).
    pub matched: Vec<&'static str>,
}

impl DocumentView {
    /// 페이지 주입용 JSON 배열.
    pub fn records_json(&self) -> String {
        serde_json::to_string(&self.records).unwrap_or_else(|_| "[]".to_string())
    }
}

impl CommentRow {
    pub fn from_comment(c: &Comment, show_missing: bool) -> Self {
        let target = c
            .annotations
            .first()
            .map(|a| {
                let key = a
                    .anchor_key
                    .as_deref()
                    .map(|k| format!("[{k}] "))
                    .unwrap_or_default();
                let mut snippet: String = a.text_snippet.chars().take(24).collect();
                if a.text_snippet.chars().count() > 24 {
                    snippet.push('…');
                }
                format!("{key}<{}> {snippet}", a.element_tag.to_lowercase())
            })
            .unwrap_or_default();
        let status = c.anchor_status();
        CommentRow {
            id: c.id.clone(),
            message: c.message.clone(),
            status: c.status.clone(),
            author: c.author_name.clone(),
            created_at: c.created_at.clone(),
            reply_count: c.replies.as_ref().map_or(0, Vec::len),
            target,
            anchor_status: status,
            anchor_checked_at: c.anchor_state.as_ref().map(|s| s.checked_at.clone()),
            target_missing: show_missing && status == AnchorStatus::Missing,
            matched: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::AnchorState, Annotation, Reply};

    fn comment(id: &str, created: &str, status: AnchorStatus, msg: &str) -> Comment {
        Comment {
            id: id.into(),
            message: msg.into(),
            created_at: created.into(),
            annotations: vec![Annotation {
                element_tag: "DIV".into(),
                anchor_key: Some(format!("key-{id}")),
                text_snippet: "본문 스니펫".into(),
                ..Default::default()
            }],
            anchor_state: Some(AnchorState {
                status,
                checked_at: String::new(),
            }),
            ..Default::default()
        }
    }

    fn ids(rows: &[CommentRow]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn sorts_by_document_order_then_time_with_missing_last() {
        let cs = vec![
            comment("a", "2026-01-03", AnchorStatus::Present, "a"),
            comment("b", "2026-01-01", AnchorStatus::Present, "b"),
            comment("m1", "2026-01-05", AnchorStatus::Missing, "m1"),
            comment("c", "2026-01-02", AnchorStatus::Present, "c"),
            comment("m0", "2026-01-04", AnchorStatus::Missing, "m0"),
        ];
        // a 와 c 가 같은 요소(순서 0), b 는 뒤쪽 요소(순서 5).
        let order = vec![
            DocumentOrder {
                id: "a".into(),
                index: 0,
            },
            DocumentOrder {
                id: "c".into(),
                index: 0,
            },
            DocumentOrder {
                id: "b".into(),
                index: 5,
            },
            DocumentOrder {
                id: "m1".into(),
                index: 1,
            },
        ];
        let rows = list_rows(&cs, &order, CommentFilter::All, "", true);
        assert_eq!(ids(&rows), ["c", "a", "b", "m0", "m1"]);
        let present = list_rows(&cs, &order, CommentFilter::Present, "", true);
        assert_eq!(ids(&present), ["c", "a", "b"]);
        let missing = list_rows(&cs, &order, CommentFilter::Missing, "", true);
        assert_eq!(ids(&missing), ["m0", "m1"]);
    }

    #[test]
    fn search_is_case_insensitive_and_reports_where_it_matched() {
        let mut with_reply = comment("r", "2026-01-01", AnchorStatus::Present, "Hello");
        with_reply.replies = Some(vec![Reply {
            body: "환불 문구".into(),
            ..Default::default()
        }]);
        let cs = vec![
            with_reply,
            comment("x", "2026-01-02", AnchorStatus::Missing, "other"),
        ];
        let rows = list_rows(&cs, &[], CommentFilter::All, "HELLO", true);
        assert_eq!(ids(&rows), ["r"]);
        assert_eq!(rows[0].matched, ["본문"]);
        assert_eq!(
            list_rows(&cs, &[], CommentFilter::All, "환불", true)[0].matched,
            ["답글"]
        );
        // 대상 정보(앵커 키)도 찾는다. 필터와 AND.
        assert_eq!(
            ids(&list_rows(&cs, &[], CommentFilter::All, "key-x", true)),
            ["x"]
        );
        assert!(list_rows(&cs, &[], CommentFilter::Present, "key-x", true).is_empty());
        assert_eq!(
            CommentFilter::parse("missing"),
            Some(CommentFilter::Missing)
        );
        assert_eq!(CommentFilter::parse("bogus"), None);
    }
}
