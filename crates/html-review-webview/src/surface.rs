//! `main` 표면의 AppKit 뷰: 왼쪽 WKWebView, 오른쪽 사이드바(핀 조작 버튼 + 댓글 목록).
//!
//! 사이드바 버튼은 페이지를 직접 조작하지 않는다. 버튼 → 송신기 `Command` → 모듈 `handle_action` →
//! 상태(`page_request`, `markers_visible`)·`Invalidate` → `update` 에서 `evaluateJavaScript` 로 페이지
//! 브리지를 부른다. 주석 모드 on/off 는 페이지가 `report-annotation` 으로 보고한 값만 그린다.

use crate::{
    init_script, markers_visible_script, page_request_script, parse_page_message,
    view_api::{CommandSender, ModuleViewFactory, SurfaceView},
    Identity, BRIDGE_JS, MESSAGE_HANDLER_NAME, SITEPING_WIDGET_JS,
};
use html_review::{actions, AnchorStatus, HtmlReviewViewState, MODULE_ID, SURFACE_MAIN};
use module_api::{Command, ModuleId, Payload, SurfaceId, SurfaceKind, ViewState};
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, sel, DefinedClass,
    MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSButton, NSButtonType, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSLayoutAttribute, NSScrollView, NSSplitView, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{
    NSEdgeInsets, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_web_kit::{
    WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration,
};
use std::{any::TypeId, cell::RefCell, path::Path, rc::Rc};

const SIDE_WIDTH: f64 = 360.0;

// ---------------------------------------------------------------------------
// Objective-C 클래스: 페이지 메시지 수신, 목록 버튼 대상
// ---------------------------------------------------------------------------

pub struct HandlerIvars {
    sender: CommandSender,
}

define_class!(
    // SAFETY: NSObject 는 하위 클래스 요건이 없고 Drop 을 구현하지 않는다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewMessageHandler"]
    #[ivars = HandlerIvars]
    pub struct MessageHandler;

    unsafe impl NSObjectProtocol for MessageHandler {}

    unsafe impl WKScriptMessageHandler for MessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            let Ok(text) = body.downcast::<NSString>() else {
                eprintln!("[html-review] 문자열이 아닌 페이지 메시지를 버림");
                return;
            };
            match parse_page_message(&text.to_string()) {
                Ok(command) => (self.ivars().sender)(command),
                Err(e) => eprintln!("[html-review] {e}"),
            }
        }
    }
);

impl MessageHandler {
    fn new(mtm: MainThreadMarker, sender: CommandSender) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HandlerIvars { sender });
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    // SAFETY: NSView 하위 클래스. 좌표계를 위에서 아래로 뒤집는 것 외에 바꾸는 것이 없다.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewFlippedView"]
    pub struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

pub struct TargetIvars {
    sender: CommandSender,
    row_ids: Rc<RefCell<Vec<String>>>,
}

define_class!(
    // SAFETY: 위와 같다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewRowTarget"]
    #[ivars = TargetIvars]
    pub struct RowTarget;

    unsafe impl NSObjectProtocol for RowTarget {}

    impl RowTarget {
        #[unsafe(method(annotateClicked:))]
        fn annotate_clicked(&self, _sender: &NSButton) {
            (self.ivars().sender)(Command { action: actions::TOGGLE_ANNOTATION, payload: Payload::Empty });
        }

        #[unsafe(method(markersClicked:))]
        fn markers_clicked(&self, _sender: &NSButton) {
            (self.ivars().sender)(Command { action: actions::TOGGLE_MARKERS, payload: Payload::Empty });
        }

        #[unsafe(method(panelClicked:))]
        fn panel_clicked(&self, _sender: &NSButton) {
            (self.ivars().sender)(Command { action: actions::OPEN_PANEL, payload: Payload::Empty });
        }

        #[unsafe(method(rowClicked:))]
        fn row_clicked(&self, sender: &NSButton) {
            let index = sender.tag();
            let id = usize::try_from(index).ok().and_then(|i| self.ivars().row_ids.borrow().get(i).cloned());
            if let Some(id) = id {
                (self.ivars().sender)(Command { action: actions::SELECT_COMMENT, payload: Payload::Text(id) });
            }
        }
    }
);

impl RowTarget {
    fn new(
        mtm: MainThreadMarker,
        sender: CommandSender,
        row_ids: Rc<RefCell<Vec<String>>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars { sender, row_ids });
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// 뷰 팩터리와 표면
// ---------------------------------------------------------------------------

/// `(mac-html-review, main)` 의 뷰 팩터리.
#[derive(Default)]
pub struct HtmlReviewViewFactory {
    pub identity: Identity,
}

impl ModuleViewFactory for HtmlReviewViewFactory {
    fn module(&self) -> ModuleId {
        MODULE_ID
    }
    fn surface(&self) -> SurfaceId {
        SURFACE_MAIN
    }
    fn kind(&self) -> SurfaceKind {
        SurfaceKind::Content
    }
    fn state_type(&self) -> TypeId {
        TypeId::of::<HtmlReviewViewState>()
    }
    fn create(&self, mtm: MainThreadMarker, sender: CommandSender) -> Box<dyn SurfaceView> {
        Box::new(HtmlReviewSurface::new(mtm, sender, self.identity.clone()))
    }
}

pub struct HtmlReviewSurface {
    mtm: MainThreadMarker,
    root: Retained<NSSplitView>,
    web: Retained<WKWebView>,
    content: Retained<WKUserContentController>,
    header: Retained<NSTextField>,
    annotate_button: Retained<NSButton>,
    markers_button: Retained<NSButton>,
    panel_button: Retained<NSButton>,
    list: Retained<NSStackView>,
    target: Retained<RowTarget>,
    row_ids: Rc<RefCell<Vec<String>>>,
    identity: Identity,
    loaded_token: Option<u64>,
    revision: Option<u64>,
    selected: Option<String>,
    /// 페이지에 마지막으로 적용한 핀 표시와 조작 요청 번호.
    applied_markers_visible: bool,
    applied_request: Option<u64>,
}

fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    l.setPreferredMaxLayoutWidth(SIDE_WIDTH - 90.0);
    l.setSelectable(true);
    l
}

impl HtmlReviewSurface {
    pub fn new(mtm: MainThreadMarker, sender: CommandSender, identity: Identity) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1200.0, 800.0));

        // 웹뷰
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        let content = unsafe { config.userContentController() };
        let handler = MessageHandler::new(mtm, sender.clone());
        unsafe {
            content.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                &NSString::from_str(MESSAGE_HANDLER_NAME),
            )
        };
        let web = unsafe {
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config)
        };
        unsafe { web.setInspectable(true) };

        // 오른쪽 목록
        let header = label("열린 파일이 없습니다.", mtm);
        header.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        let list = NSStackView::new(mtm);
        list.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        list.setAlignment(NSLayoutAttribute::Leading);
        list.setSpacing(10.0);
        list.setTranslatesAutoresizingMaskIntoConstraints(false);
        // 목록이 위에서부터 쌓이도록 뒤집힌 문서 뷰에 넣는다.
        let document = FlippedView::new(mtm);
        document.setTranslatesAutoresizingMaskIntoConstraints(false);
        document.addSubview(&list);
        list.leadingAnchor()
            .constraintEqualToAnchor(&document.leadingAnchor())
            .setActive(true);
        list.trailingAnchor()
            .constraintEqualToAnchor(&document.trailingAnchor())
            .setActive(true);
        list.topAnchor()
            .constraintEqualToAnchor(&document.topAnchor())
            .setActive(true);
        list.bottomAnchor()
            .constraintEqualToAnchor(&document.bottomAnchor())
            .setActive(true);
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&document));
        let clip = scroll.contentView();
        document
            .leadingAnchor()
            .constraintEqualToAnchor(&clip.leadingAnchor())
            .setActive(true);
        document
            .trailingAnchor()
            .constraintEqualToAnchor(&clip.trailingAnchor())
            .setActive(true);
        document
            .topAnchor()
            .constraintEqualToAnchor(&clip.topAnchor())
            .setActive(true);

        let side = NSStackView::new(mtm);
        side.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        side.setAlignment(NSLayoutAttribute::Leading);
        side.setEdgeInsets(NSEdgeInsets {
            top: 12.0,
            left: 12.0,
            bottom: 12.0,
            right: 12.0,
        });
        side.setSpacing(12.0);
        let title = NSTextField::labelWithString(&NSString::from_str("댓글"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        side.addArrangedSubview(&title);
        side.addArrangedSubview(&header);
        side.addArrangedSubview(&scroll);
        side.widthAnchor()
            .constraintEqualToConstant(SIDE_WIDTH)
            .setActive(true);
        scroll
            .widthAnchor()
            .constraintEqualToConstant(SIDE_WIDTH - 24.0)
            .setActive(true);

        let root = NSSplitView::initWithFrame(NSSplitView::alloc(mtm), frame);
        root.setVertical(true);
        root.addArrangedSubview(&web);
        root.addArrangedSubview(&side);
        root.setHoldingPriority_forSubviewAtIndex(250.0, 0);
        root.setHoldingPriority_forSubviewAtIndex(750.0, 1);

        let row_ids = Rc::new(RefCell::new(Vec::new()));
        let target = RowTarget::new(mtm, sender, row_ids.clone());
        let button = |title: &str, action| unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&target),
                Some(action),
                mtm,
            )
        };
        let annotate_button = button("＋ 새 댓글", sel!(annotateClicked:));
        // 누름 상태로 주석 모드를 보인다(상태는 update 가 모듈 값으로 덮어쓴다).
        annotate_button.setButtonType(NSButtonType::PushOnPushOff);
        let markers_button = button("핀 숨기기", sel!(markersClicked:));
        let panel_button = button("상세 패널", sel!(panelClicked:));
        let controls = NSStackView::new(mtm);
        controls.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        controls.setSpacing(8.0);
        controls.addArrangedSubview(&annotate_button);
        controls.addArrangedSubview(&markers_button);
        controls.addArrangedSubview(&panel_button);
        let hint = NSTextField::labelWithString(
            &NSString::from_str("새 댓글: 페이지에서 요소를 클릭(드래그하면 영역) · Esc 로 취소"),
            mtm,
        );
        hint.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        hint.setTextColor(Some(&NSColor::secondaryLabelColor()));
        side.insertArrangedSubview_atIndex(&controls, 1);
        side.insertArrangedSubview_atIndex(&hint, 2);
        Self {
            mtm,
            root,
            web,
            content,
            header,
            annotate_button,
            markers_button,
            panel_button,
            list,
            target,
            row_ids,
            identity,
            loaded_token: None,
            revision: None,
            selected: None,
            applied_markers_visible: true,
            applied_request: None,
        }
    }

    /// 문서를 웹뷰에 연다. 주입 스크립트를 이 문서의 것으로 바꾼 뒤 읽는다.
    fn load_document(&self, state: &html_review::DocumentView, markers_visible: bool) {
        let mtm = self.mtm;
        let script = |source: &str, at: WKUserScriptInjectionTime| unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(source),
                at,
                true,
            )
        };
        unsafe {
            self.content.removeAllUserScripts();
            self.content.addUserScript(&script(
                &init_script(state, &self.identity, markers_visible),
                WKUserScriptInjectionTime::AtDocumentStart,
            ));
            self.content.addUserScript(&script(
                SITEPING_WIDGET_JS,
                WKUserScriptInjectionTime::AtDocumentEnd,
            ));
            self.content
                .addUserScript(&script(BRIDGE_JS, WKUserScriptInjectionTime::AtDocumentEnd));
        }
        let file = NSURL::fileURLWithPath(&NSString::from_str(&state.path.to_string_lossy()));
        let dir = state.path.parent().unwrap_or(Path::new("/"));
        let dir =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&dir.to_string_lossy()), true);
        unsafe { self.web.loadFileURL_allowingReadAccessToURL(&file, &dir) };
    }

    fn unload(&self) {
        unsafe {
            self.content.removeAllUserScripts();
            self.web
                .loadHTMLString_baseURL(&NSString::from_str("<html><body></body></html>"), None);
        }
    }

    fn eval(&self, js: &str) {
        unsafe {
            self.web
                .evaluateJavaScript_completionHandler(&NSString::from_str(js), None)
        };
    }

    fn render_controls(&self, s: &HtmlReviewViewState) {
        let open = s.document.is_some();
        for b in [
            &self.annotate_button,
            &self.markers_button,
            &self.panel_button,
        ] {
            b.setEnabled(open);
        }
        let (title, state) = if s.annotating {
            ("✕ 선택 취소 (Esc)", NSControlStateValueOn)
        } else {
            ("＋ 새 댓글", NSControlStateValueOff)
        };
        self.annotate_button.setTitle(&NSString::from_str(title));
        self.annotate_button.setState(state);
        self.markers_button
            .setTitle(&NSString::from_str(if s.markers_visible {
                "핀 숨기기"
            } else {
                "핀 표시"
            }));
    }

    fn render_list(&self, s: &HtmlReviewViewState) {
        let mtm = self.mtm;
        let mut header = Vec::new();
        match &s.document {
            Some(d) => {
                header.push(format!("파일: {}", d.path.display()));
                header.push(format!(
                    "저장: {} — {}",
                    d.store_kind,
                    d.store_location.display()
                ));
                let missing = if s.show_missing_targets || s.missing_count > 0 {
                    format!(" · 대상 요소 없음 {}개", s.missing_count)
                } else {
                    String::new()
                };
                header.push(format!("댓글 {}개{missing}", s.comments.len()));
            }
            None if s.loading => header.push("여는 중…".into()),
            None => header.push("열린 파일이 없습니다.".into()),
        }
        if s.loading && s.document.is_some() {
            header.push("다른 파일을 여는 중…".into());
        }
        if let Some(e) = &s.error {
            header.push(format!("오류: {e}"));
        }
        self.header
            .setStringValue(&NSString::from_str(&header.join("\n")));
        if s.error.is_some() {
            self.header.setTextColor(Some(&NSColor::systemRedColor()));
        } else {
            self.header
                .setTextColor(Some(&NSColor::secondaryLabelColor()));
        }

        for v in self.list.arrangedSubviews().iter() {
            self.list.removeArrangedSubview(&v);
            v.removeFromSuperview();
        }
        let mut ids = Vec::with_capacity(s.comments.len());
        for (i, row) in s.comments.iter().enumerate() {
            ids.push(row.id.clone());
            let selected = s.selected.as_deref() == Some(row.id.as_str());
            let mut lines = vec![format!(
                "{}{}. {}",
                if selected { "▶ " } else { "" },
                i + 1,
                row.message
            )];
            lines.push(format!("   {}", row.target));
            let status = match row.anchor_status {
                AnchorStatus::Missing if row.target_missing => "⚠ 대상 요소 없음".to_string(),
                AnchorStatus::Missing => String::new(),
                AnchorStatus::Hidden => "· 대상 요소 숨김(크기 없음)".to_string(),
                AnchorStatus::Present => "· 대상 요소 있음".to_string(),
                AnchorStatus::Unknown => "· 위치 확인 전".to_string(),
            };
            let meta = format!(
                "   {} · {} · 답글 {}",
                row.status, row.author, row.reply_count
            );
            lines.push(meta);
            if !status.is_empty() {
                lines.push(format!("   {status}"));
            }
            let text = label(&lines.join("\n"), mtm);
            if row.target_missing {
                text.setTextColor(Some(&NSColor::systemRedColor()));
            }
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("보기"),
                    Some(&self.target),
                    Some(sel!(rowClicked:)),
                    mtm,
                )
            };
            button.setTag(i as isize);
            let line = NSStackView::new(mtm);
            line.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
            line.setAlignment(NSLayoutAttribute::Top);
            line.addArrangedSubview(&button);
            line.addArrangedSubview(&text);
            self.list.addArrangedSubview(&line);
        }
        if s.comments.is_empty() && s.document.is_some() {
            let hint = label(
                "아직 댓글이 없습니다. 위의 \"새 댓글\" 을 누르고 페이지에서 요소를 클릭하세요.",
                mtm,
            );
            self.list.addArrangedSubview(&hint);
        }
        *self.row_ids.borrow_mut() = ids;
    }
}

impl SurfaceView for HtmlReviewSurface {
    fn ns_view(&self) -> Retained<NSView> {
        Retained::into_super(self.root.clone())
    }

    fn update(&mut self, state: &ViewState) -> Result<(), String> {
        let s = state
            .downcast_ref::<HtmlReviewViewState>()
            .ok_or_else(|| "표면 main 의 상태 타입이 HtmlReviewViewState 가 아님".to_string())?;
        if self.revision == Some(s.revision) {
            return Ok(());
        }
        self.revision = Some(s.revision);

        let token = s.document.as_ref().map(|d| d.token);
        if token != self.loaded_token {
            match &s.document {
                Some(d) => self.load_document(d, s.markers_visible),
                None => self.unload(),
            }
            self.loaded_token = token;
            self.selected = None;
            // 새 페이지는 초기값으로 핀 표시를 받고, 이전 문서의 요청은 실행하지 않는다.
            self.applied_markers_visible = s.markers_visible;
            self.applied_request = s.page_request.map(|r| r.seq);
        }
        if s.markers_visible != self.applied_markers_visible {
            self.eval(&markers_visible_script(s.markers_visible));
            self.applied_markers_visible = s.markers_visible;
        }
        if let Some(r) = s.page_request {
            if self.applied_request != Some(r.seq) {
                self.eval(page_request_script(r.kind));
                self.applied_request = Some(r.seq);
            }
        }
        if s.selected != self.selected {
            if let Some(id) = &s.selected {
                let js = format!(
                    "window.__htmlReview && window.__htmlReview.select({})",
                    serde_json::to_string(id).unwrap_or_default()
                );
                self.eval(&js);
            }
            self.selected = s.selected.clone();
        }
        self.render_controls(s);
        self.render_list(s);
        Ok(())
    }
}

impl Drop for HtmlReviewSurface {
    fn drop(&mut self) {
        // 송신기 해제: 교체된 뷰의 페이지 메시지가 더는 들어오지 않게 한다.
        unsafe {
            self.content
                .removeScriptMessageHandlerForName(&NSString::from_str(MESSAGE_HANDLER_NAME));
            self.content.removeAllUserScripts();
        }
    }
}
