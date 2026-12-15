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
    /// 표시 순서(최신 먼저)의 댓글 행.
    pub comments: Vec<CommentRow>,
    /// 대상 요소를 찾지 못한 댓글 수.
    pub missing_count: usize,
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
    OpenPanel,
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
        }
    }
}
