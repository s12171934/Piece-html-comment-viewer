//! HTML 리뷰 모듈의 AppKit 뷰 어댑터(셸 `shell-app` 쪽 코드).
//!
//! - `WKWebView` 로 로컬 HTML 을 `loadFileURL(_:allowingReadAccessTo:)` 로 연다(읽기 허용은 파일 폴더).
//! - `WKUserScript` 로 초기 댓글(문서 시작), SitePing 위젯 IIFE 와 브리지(문서 끝)를 문자열로 주입한다.
//! - `WKScriptMessageHandler` 가 페이지 메시지를 `Command` 로 바꿔 셸이 발급한 송신기로 보낸다.
//! - 오른쪽 목록은 `view_state` 의 `HtmlReviewViewState` 를 `downcast_ref` 로 읽어 그린다.
//!
//! 페이지 메시지 해석과 주입 스크립트 생성은 플랫폼과 무관해 어디서나 테스트한다.

use html_review::{actions, DocumentView, PageRequestKind};
use module_api::{ActionId, Command, Payload};
use serde::Deserialize;

#[cfg(target_os = "macos")]
mod surface;
#[cfg(target_os = "macos")]
pub mod view_api;
#[cfg(target_os = "macos")]
pub use surface::{HtmlReviewSurface, HtmlReviewViewFactory};

/// 포크(feat/sidebar-controls-trim)에서 빌드한 SitePing 위젯 IIFE. 출처는 THIRD_PARTY_NOTICES.md.
pub const SITEPING_WIDGET_JS: &str = include_str!("../assets/siteping-widget.global.js");
/// 페이지 안의 SitepingStore 구현과 네이티브 연결.
pub const BRIDGE_JS: &str = include_str!("../assets/bridge.js");
/// `window.webkit.messageHandlers.<이름>`.
pub const MESSAGE_HANDLER_NAME: &str = "htmlReview";
/// 위젯 `projectName`.
pub const PROJECT_NAME: &str = "mac-html-review";

/// 댓글 작성자 정보. 위젯의 이름·이메일 입력 창을 띄우지 않기 위해 주입한다.
#[derive(Clone, Debug)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            name: "로컬 리뷰어".into(),
            email: "reviewer@localhost".into(),
        }
    }
}

/// 문서 시작 시 주입할 스크립트: 토큰·작성자·저장된 댓글·핀 표시 초기값.
pub fn init_script(doc: &DocumentView, identity: &Identity, markers_visible: bool) -> String {
    let init = serde_json::json!({
        "token": doc.token,
        "projectName": PROJECT_NAME,
        "identity": { "name": identity.name, "email": identity.email },
        "records": doc.records,
        "markersVisible": markers_visible,
    });
    format!("window.__HTML_REVIEW_INIT__ = {init};")
}

/// 페이지 조작 요청을 실행할 스크립트(브리지 `window.__htmlReview`).
pub fn page_request_script(kind: PageRequestKind) -> &'static str {
    match kind {
        PageRequestKind::StartAnnotation => {
            "window.__htmlReview && window.__htmlReview.startAnnotation();"
        }
        PageRequestKind::CancelAnnotation => {
            "window.__htmlReview && window.__htmlReview.cancelAnnotation();"
        }
        PageRequestKind::OpenPanel => "window.__htmlReview && window.__htmlReview.openPanel();",
    }
}

/// 핀 표시를 적용할 스크립트.
pub fn markers_visible_script(visible: bool) -> String {
    format!("window.__htmlReview && window.__htmlReview.setMarkersVisible({visible});")
}

#[derive(Deserialize)]
struct PageMessage {
    action: String,
    payload: String,
}

/// 페이지가 보낸 메시지(`{"action", "payload"}` JSON 문자열)를 명령으로 바꾼다. 페이지가 보낼 수
/// 있는 명령만 받는다(`open-file` 같은 명령은 거절).
pub fn parse_page_message(body: &str) -> Result<Command, String> {
    const FROM_PAGE: [ActionId; 5] = [
        actions::SYNC_COMMENTS,
        actions::UPSERT_COMMENT,
        actions::DELETE_COMMENT,
        actions::REPORT_ANCHORS,
        actions::REPORT_ANNOTATION,
    ];
    let msg: PageMessage =
        serde_json::from_str(body).map_err(|e| format!("페이지 메시지 형식 오류: {e}"))?;
    let action = FROM_PAGE
        .into_iter()
        .find(|a| a.0 == msg.action)
        .ok_or_else(|| format!("페이지가 보낼 수 없는 명령 `{}`", msg.action))?;
    Ok(Command {
        action,
        payload: Payload::Text(msg.payload),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use html_review::StoreKind;

    #[test]
    fn parses_known_page_messages_only() {
        let c = parse_page_message(
            r#"{"action":"report-anchors","payload":"{\"token\":1,\"statuses\":[]}"}"#,
        )
        .unwrap();
        assert!(c.action == actions::REPORT_ANCHORS);
        assert!(matches!(c.payload, Payload::Text(ref t) if t.contains("statuses")));
        assert!(parse_page_message(r#"{"action":"open-file","payload":"/etc/passwd"}"#).is_err());
        // 사이드바 버튼 명령은 페이지가 보낼 수 없다.
        assert!(parse_page_message(r#"{"action":"toggle-markers","payload":""}"#).is_err());
        let a = parse_page_message(
            r#"{"action":"report-annotation","payload":"{\"token\":1,\"active\":true}"}"#,
        )
        .unwrap();
        assert!(a.action == actions::REPORT_ANNOTATION);
        assert!(parse_page_message("not json").is_err());
    }

    #[test]
    fn init_script_embeds_token_and_records() {
        let doc = DocumentView {
            path: "/tmp/a.html".into(),
            token: 42,
            content_hash: String::new(),
            store_kind: StoreKind::AppData,
            store_location: "/tmp/x.json".into(),
            records: vec![html_review::Comment {
                id: "fb-1".into(),
                message: "</script> 따옴표\"".into(),
                ..Default::default()
            }],
        };
        let s = init_script(&doc, &Identity::default(), false);
        let json = s
            .strip_prefix("window.__HTML_REVIEW_INIT__ = ")
            .unwrap()
            .strip_suffix(';')
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v["token"], 42);
        assert_eq!(v["records"][0]["id"], "fb-1");
        assert_eq!(v["projectName"], PROJECT_NAME);
        assert_eq!(v["markersVisible"], false);
    }

    #[test]
    fn assets_are_bundled() {
        assert!(SITEPING_WIDGET_JS.starts_with("var SitePing="));
        assert!(
            SITEPING_WIDGET_JS.contains("markers:status"),
            "포크 위젯(markers:status) 이어야 함"
        );
        assert!(BRIDGE_JS.contains("markers:status") && BRIDGE_JS.contains(MESSAGE_HANDLER_NAME));
        // 사이드바 제어용 포크 API(showFab, elementInspector, startAnnotation…)를 쓴다.
        for api in [
            "startAnnotation",
            "cancelAnnotation",
            "setMarkersVisible",
            "elementInspector",
        ] {
            assert!(SITEPING_WIDGET_JS.contains(api), "위젯에 {api} 없음");
            assert!(BRIDGE_JS.contains(api), "브리지에 {api} 없음");
        }
        assert!(
            !SITEPING_WIDGET_JS.contains("html2canvas"),
            "경량화한 위젯이어야 함"
        );
    }
}
