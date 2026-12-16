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
mod panes;
#[cfg(target_os = "macos")]
mod surface;
#[cfg(target_os = "macos")]
pub mod view_api;
pub mod zoom;
#[cfg(target_os = "macos")]
pub use surface::{HtmlReviewSurface, HtmlReviewViewFactory};

/// 포크(feat/trim-2)에서 빌드한 SitePing 위젯 IIFE. 출처는 THIRD_PARTY_NOTICES.md.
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
pub fn init_script(
    doc: &DocumentView,
    identity: &Identity,
    markers_visible: bool,
    dom_tree: bool,
) -> String {
    let init = serde_json::json!({
        "token": doc.token,
        "projectName": PROJECT_NAME,
        "identity": { "name": identity.name, "email": identity.email },
        "records": doc.records,
        "markersVisible": markers_visible,
        "domTree": dom_tree,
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
    }
}

/// 브리지 함수 하나를 JSON 인자로 부르는 스크립트.
pub fn bridge_call(function: &str, arg: &serde_json::Value) -> String {
    format!("window.__htmlReview && window.__htmlReview.{function}({arg});")
}

/// 페이지가 보내는 DOM 트리의 노드(문서 순서, 부모가 먼저).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DomNode {
    pub id: String,
    /// 부모 노드 ID, 루트(body)는 빈 문자열.
    pub parent: String,
    pub depth: usize,
    pub tag: String,
    pub element_id: String,
    pub classes: String,
    pub key: String,
    pub text: String,
    pub children: usize,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct DomTree {
    pub token: u64,
    pub nodes: Vec<DomNode>,
    pub truncated: bool,
}

impl DomNode {
    /// 트리 행 글자: `<tag#id.class [key]> 텍스트`.
    pub fn label(&self) -> String {
        let mut s = format!("<{}", self.tag);
        if !self.element_id.is_empty() {
            s.push('#');
            s.push_str(&self.element_id);
        }
        if !self.classes.is_empty() {
            s.push('.');
            s.push_str(&self.classes);
        }
        s.push('>');
        if !self.key.is_empty() {
            s.push_str(&format!(" [{}]", self.key));
        }
        if !self.text.is_empty() {
            s.push_str(&format!(" {}", self.text));
        }
        s
    }
}

/// 페이지 메시지: 모듈 명령이거나, 뷰 어댑터가 직접 그리는 DOM 트리.
pub enum PageEvent {
    Command(Command),
    DomTree(DomTree),
    /// 우클릭 직후 보고: 그 자리에 댓글을 달 수 있는 텍스트 선택이 있는지. 네이티브 메뉴의
    /// 「선택한 텍스트에 댓글 달기」 를 넣을지 정한다(메뉴보다 먼저 도착한다).
    ContextSelection(bool),
}

/// 페이지 메시지를 해석한다. `dom-tree` 는 저장하지 않는 표시용 데이터라 모듈을 거치지 않는다.
pub fn parse_page_event(body: &str) -> Result<PageEvent, String> {
    let msg: PageMessage =
        serde_json::from_str(body).map_err(|e| format!("페이지 메시지 형식 오류: {e}"))?;
    if msg.action == "context-selection" {
        return Ok(PageEvent::ContextSelection(msg.payload == "true"));
    }
    if msg.action == "dom-tree" {
        return serde_json::from_str(&msg.payload)
            .map(PageEvent::DomTree)
            .map_err(|e| format!("DOM 트리 형식 오류: {e}"));
    }
    parse_page_message(body).map(PageEvent::Command)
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
    const FROM_PAGE: [ActionId; 8] = [
        actions::SYNC_COMMENTS,
        actions::UPSERT_COMMENT,
        actions::DELETE_COMMENT,
        actions::REPORT_ANCHORS,
        actions::REPORT_ANNOTATION,
        actions::REPORT_ORDER,
        // 핀 클릭 → 목록 선택.
        actions::SELECT_COMMENT,
        // 드래그로 고른 텍스트를 원본에서 감싼 새 영역.
        actions::WRAP_TEXT,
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
        let s = init_script(&doc, &Identity::default(), false, true);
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
        assert_eq!(v["domTree"], true);
    }

    #[test]
    fn dom_tree_messages_bypass_the_module() {
        let body = serde_json::json!({
            "action": "dom-tree",
            "payload": serde_json::json!({"token": 3, "truncated": false, "nodes": [{
                "id": "n1", "parent": "", "depth": 0, "tag": "div", "elementId": "cards",
                "classes": "grid", "key": "card-A", "text": "", "children": 2
            }]}).to_string(),
        })
        .to_string();
        match parse_page_event(&body).unwrap() {
            PageEvent::DomTree(t) => {
                assert_eq!(t.token, 3);
                assert_eq!(t.nodes[0].label(), "<div#cards.grid> [card-A]");
            }
            _ => panic!("DOM 트리여야 함"),
        }
        let cmd = r#"{"action":"select-comment","payload":"fb-1"}"#;
        assert!(
            matches!(parse_page_event(cmd), Ok(PageEvent::Command(c)) if c.action == actions::SELECT_COMMENT)
        );
        assert!(parse_page_event(r#"{"action":"toggle-dom-tree","payload":""}"#).is_err());
        assert!(matches!(
            parse_page_event(r#"{"action":"context-selection","payload":"true"}"#),
            Ok(PageEvent::ContextSelection(true))
        ));
        let wrap = r#"{"action":"wrap-text","payload":"{}"}"#;
        assert!(
            matches!(parse_page_event(wrap), Ok(PageEvent::Command(c)) if c.action == actions::WRAP_TEXT)
        );
        assert_eq!(
            bridge_call("inspectNode", &serde_json::json!("n1")),
            "window.__htmlReview && window.__htmlReview.inspectNode(\"n1\");"
        );
    }

    #[test]
    fn bridge_exposes_context_menu_comment() {
        // 네이티브 우클릭 메뉴 항목이 부르는 함수와 그 대상을 기억하는 contextmenu 처리.
        assert!(BRIDGE_JS.contains("commentOnContextTarget: commentOnContextTarget"));
        assert!(BRIDGE_JS.contains("commentOnTextSelection: commentOnTextSelection"));
        assert!(BRIDGE_JS.contains("addEventListener(\"contextmenu\""));
        assert_eq!(
            bridge_call("commentOnContextTarget", &serde_json::Value::Null),
            "window.__htmlReview && window.__htmlReview.commentOnContextTarget(null);"
        );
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
            "commentOn",
            "anchorElement",
        ] {
            assert!(SITEPING_WIDGET_JS.contains(api), "위젯에 {api} 없음");
            assert!(BRIDGE_JS.contains(api), "브리지에 {api} 없음");
        }
        assert!(
            !SITEPING_WIDGET_JS.contains("html2canvas"),
            "경량화한 위젯이어야 함"
        );
        // feat/trim-2: 패널·FAB·HTTP 클라이언트를 코드째 지운 빌드(store 만 받는다).
        // 브리지가 넘기는 showFab/showPanel 은 이 빌드에서 읽지 않는다(지운 기능의 스위치).
        assert!(
            SITEPING_WIDGET_JS.contains("This build has no HTTP client"),
            "feat/trim-2 빌드여야 함"
        );
        assert!(!SITEPING_WIDGET_JS.contains("sp-panel"), "패널이 남아 있음");
    }
}
