//! 댓글 데이터 모델. 필드 이름은 SitePing `FeedbackRecord`/`AnnotationRecord`/`CommentRecord`
//! 의 JSON 표현(camelCase)을 그대로 따르고, 모르는 필드는 `extra` 로 보존해 왕복 손실이 없다.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 저장 파일의 형식 버전.
pub const FILE_FORMAT: u32 = 1;

/// 댓글 하나 = SitePing 피드백 하나.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Comment {
    pub id: String,
    pub client_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub message: String,
    /// `open` · `in_progress` · `resolved` · `wont_fix`
    pub status: String,
    pub project_name: String,
    pub url: String,
    pub url_pattern: Option<String>,
    pub author_name: String,
    pub author_email: String,
    pub viewport: String,
    pub user_agent: String,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub annotations: Vec<Annotation>,
    /// 답글. SitePing 의 `comments` 필드.
    #[serde(rename = "comments", skip_serializing_if = "Option::is_none")]
    pub replies: Option<Vec<Reply>>,
    pub screenshot_url: Option<String>,
    pub screenshot_region: Option<Value>,
    pub diagnostics: Option<Value>,
    /// 마지막으로 보고된 앵커 상태. SitePing 에는 없는 이 모듈의 필드.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<AnchorState>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// 앵커 하나 = SitePing `AnnotationRecord`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Annotation {
    pub id: String,
    pub feedback_id: String,
    pub css_selector: String,
    pub xpath: String,
    pub text_snippet: String,
    pub element_tag: String,
    pub element_id: Option<String>,
    pub text_prefix: String,
    pub text_suffix: String,
    pub fingerprint: String,
    pub neighbor_text: String,
    /// 가장 가까운 조상의 `data-feedback-anchor` 값. 재매칭의 1순위 키.
    pub anchor_key: Option<String>,
    pub x_pct: f64,
    pub y_pct: f64,
    pub w_pct: f64,
    pub h_pct: f64,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub viewport_w: f64,
    pub viewport_h: f64,
    pub device_pixel_ratio: f64,
    pub created_at: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// 답글 = SitePing `CommentRecord`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reply {
    pub id: String,
    pub feedback_id: String,
    pub body: String,
    pub author_name: String,
    pub author_email: String,
    pub author_role: String,
    pub client_id: String,
    pub created_at: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// 대상 요소의 상태.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorStatus {
    /// 대상 요소가 있고 핀이 표시된다.
    Present,
    /// 대상 요소는 DOM 에 있지만 크기가 없어(display:none 등) 핀을 숨겼다.
    Hidden,
    /// 대상 요소를 찾지 못했다 — 목록에 "대상 요소 없음".
    Missing,
    /// 아직 보고가 없다.
    #[default]
    Unknown,
}

/// 마지막 앵커 상태와 그 시각.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnchorState {
    pub status: AnchorStatus,
    pub checked_at: String,
}

/// 저장 파일 한 개(문서 하나).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentFile {
    pub format: u32,
    pub document: DocumentMeta,
    pub comments: Vec<Comment>,
}

/// 저장할 때의 문서 정보. 내용 해시는 메타데이터일 뿐 키가 아니다.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocumentMeta {
    /// 정규화한 절대 경로.
    pub path: String,
    /// 저장 시점 HTML 내용의 SHA-256(hex).
    pub content_hash: String,
    pub saved_at: String,
}

/// 페이지가 보고하는 앵커 하나의 배치(포크 위젯의 `markers:status` 항목).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerStatus {
    pub feedback_id: String,
    #[serde(default)]
    pub annotation_index: usize,
    /// `placed` · `hidden` · `missing`
    pub placement: String,
}

impl AnchorStatus {
    /// 앵커 여러 개의 배치를 댓글 하나의 상태로 합친다: 하나라도 핀이 서면 Present, 아니면
    /// 하나라도 DOM 에 있으면 Hidden, 모두 못 찾으면 Missing.
    pub fn aggregate<'a>(placements: impl IntoIterator<Item = &'a str>) -> AnchorStatus {
        let mut any = false;
        let mut hidden = false;
        for p in placements {
            any = true;
            match p {
                "placed" => return AnchorStatus::Present,
                "hidden" => hidden = true,
                _ => {}
            }
        }
        match (any, hidden) {
            (false, _) => AnchorStatus::Unknown,
            (true, true) => AnchorStatus::Hidden,
            (true, false) => AnchorStatus::Missing,
        }
    }
}

impl Comment {
    pub fn anchor_status(&self) -> AnchorStatus {
        self.anchor_state
            .as_ref()
            .map(|s| s.status)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"id":"fb-1","clientId":"c-1","type":"bug","message":"글자 깨짐","status":"open",
      "projectName":"p","url":"/x.html","urlPattern":null,"authorName":"a","authorEmail":"a@b","viewport":"1x1",
      "userAgent":"ua","resolvedAt":null,"createdAt":"2026-01-01T00:00:00.000Z","updatedAt":"2026-01-01T00:00:00.000Z",
      "annotations":[{"id":"an-1","feedbackId":"fb-1","cssSelector":"div","xpath":"/html","textSnippet":"t",
        "elementTag":"DIV","elementId":null,"textPrefix":"","textSuffix":"","fingerprint":"1:2:3","neighborText":"",
        "anchorKey":"card-A","xPct":0.1,"yPct":0.2,"wPct":0.3,"hPct":0.4,"scrollX":0,"scrollY":0,"viewportW":800,
        "viewportH":600,"devicePixelRatio":2,"createdAt":"2026-01-01T00:00:00.000Z","futureField":7}],
      "comments":[],"screenshotUrl":null,"screenshotRegion":null,"diagnostics":null,"somethingNew":{"k":1}}"#;

    #[test]
    fn round_trips_siteping_record_including_unknown_fields() {
        let c: Comment = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(c.annotations[0].anchor_key.as_deref(), Some("card-A"));
        assert_eq!(c.annotations[0].extra["futureField"], 7);
        let back: Value = serde_json::to_value(&c).unwrap();
        let orig: Value = serde_json::from_str(SAMPLE).unwrap();
        // 숫자 표기(0 ↔ 0.0)만 다를 수 있으므로 키 집합과 다시 읽은 값을 비교한다.
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&back), keys(&orig));
        assert_eq!(keys(&back["annotations"][0]), keys(&orig["annotations"][0]));
        assert_eq!(back["somethingNew"], orig["somethingNew"]);
        assert_eq!(back["urlPattern"], Value::Null);
        assert_eq!(serde_json::from_value::<Comment>(back).unwrap(), c);
    }

    #[test]
    fn aggregate_rules() {
        assert_eq!(
            AnchorStatus::aggregate(["missing", "placed"]),
            AnchorStatus::Present
        );
        assert_eq!(
            AnchorStatus::aggregate(["missing", "hidden"]),
            AnchorStatus::Hidden
        );
        assert_eq!(AnchorStatus::aggregate(["missing"]), AnchorStatus::Missing);
        assert_eq!(AnchorStatus::aggregate([]), AnchorStatus::Unknown);
    }
}
