//! `main` 표면의 AppKit 뷰: 3단 배치.
//!
//! ```text
//! 좌측 사이드바(파일)    │ 가운데 WKWebView │ 우측 사이드바(댓글)
//!  폴더 선택·새로고침    │                  │  조작: 새 댓글·핀·DOM 트리
//!  폴더 경로·상태        │                  │  현재 파일·저장 위치·개수
//!  HTML 파일 목록        │                  │  필터·검색·결과
//!  (열린 파일 강조,      │                  │  댓글 목록 ┬ (위아래 분할)
//!   댓글·대상 없음 수)   │                  │  DOM 트리  ┘
//! ```
//!
//! 상태를 바꾸는 조작은 페이지를 직접 건드리지 않는다. 버튼 → 송신기 `Command` → 모듈 `handle_action` →
//! 상태·`Invalidate` → `update` 에서 `evaluateJavaScript` 로 페이지 브리지를 부른다. 주석 모드 on/off 는
//! 페이지가 `report-annotation` 으로 보고한 값만 그린다.
//!
//! 순수 표시 조작은 뷰 안에서 끝낸다: 목록 행·DOM 트리 행 hover 의 요소 강조, DOM 트리 펼치기/접기,
//! 페이지가 보내는 DOM 트리 데이터(`dom-tree`, 저장하지 않음).
//!
//! 사이드바 너비·접힘과 목록/트리 비율은 `panes` 가 맡는다(분할선 끌기·두 번 클릭, 웹뷰 위 접기 막대).
//!
//! 폴더 선택 패널은 어댑터가 만들지 않는다. 셸이 준 [`FolderPicker`] 를 부르고, 받은 경로를
//! `set-folder` 명령으로 보낸다. 선택기가 없으면 버튼을 끈다.

use crate::zoom::{next_page_zoom, ZoomKey};
use crate::{
    bridge_call, init_script, markers_visible_script, page_request_script,
    panes::{match_width, Fit, PaneControl, PaneParts, ResizableSplit},
    parse_page_event,
    view_api::{CommandSender, FolderPicker, ModuleViewFactory, SurfaceView},
    DomTree, Identity, PageEvent, BRIDGE_JS, MESSAGE_HANDLER_NAME, SITEPING_WIDGET_JS,
};
use html_review::{
    actions, open_file_command, set_folder_command, AnchorStatus, CommentFilter,
    HtmlReviewViewState, PaneLayout, MODULE_ID, SURFACE_MAIN,
};
use module_api::{Command, ModuleId, Payload, SurfaceId, SurfaceKind, ViewState};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSButtonType, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSFont, NSLayoutAttribute,
    NSLayoutConstraintOrientation, NSLineBreakMode, NSMenu, NSMenuItem, NSScrollView,
    NSSearchField, NSSegmentSwitchTracking, NSSegmentedControl, NSStackView,
    NSStackViewDistribution, NSStackViewGravity, NSTextAlignment, NSTextField, NSTrackingArea,
    NSTrackingAreaOptions, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{
    NSArray, NSEdgeInsets, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_web_kit::{
    WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration,
};
use std::{
    any::TypeId,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

/// 사이드바 안쪽 여백. 사이드바 너비는 [`PaneLayout`] 이 정하고 사용자가 끌어 바꾼다.
const INSET: f64 = 12.0;
/// 댓글 목록(스크롤) 안 글이 사이드바 너비에서 더 잃는 폭: 세로 스크롤 막대와 목록 안쪽 여백.
/// 빼지 않으면 줄바꿈 기준폭이 실제 폭보다 넓어, 특정 너비에서 한 줄 높이에 두 줄을 그린다.
const LIST_EXTRA: f64 = 13.0;
/// 한 번에 그리는 DOM 트리 행 수 상한(펼친 노드 기준). 넘으면 안내 문구를 붙인다.
const MAX_TREE_ROWS: usize = 600;

type Callback = Box<dyn Fn()>;

fn eval(web: &WKWebView, js: &str) {
    unsafe { web.evaluateJavaScript_completionHandler(&NSString::from_str(js), None) };
}

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

// ---------------------------------------------------------------------------
// Objective-C 클래스
// ---------------------------------------------------------------------------

pub struct HandlerIvars {
    sender: CommandSender,
    dom: Rc<dyn Fn(DomTree)>,
    /// 마지막 우클릭 자리에 텍스트 선택이 있었는지(웹뷰와 같이 본다).
    text_selection: Rc<Cell<bool>>,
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
            match parse_page_event(&text.to_string()) {
                Ok(PageEvent::Command(command)) => (self.ivars().sender)(command),
                Ok(PageEvent::DomTree(tree)) => (self.ivars().dom)(tree),
                Ok(PageEvent::ContextSelection(on)) => self.ivars().text_selection.set(on),
                Err(e) => eprintln!("[html-review] {e}"),
            }
        }
    }
);

impl MessageHandler {
    fn new(
        mtm: MainThreadMarker,
        sender: CommandSender,
        dom: Rc<dyn Fn(DomTree)>,
        text_selection: Rc<Cell<bool>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HandlerIvars {
            sender,
            dom,
            text_selection,
        });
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

/// 페이지 우클릭 메뉴 위쪽에 넣는 항목 제목.
const CONTEXT_COMMENT_TITLE: &str = "이 요소에 댓글 달기";
/// 텍스트를 드래그해 고른 뒤 우클릭하면 맨 위에 넣는 항목 제목.
const CONTEXT_TEXT_COMMENT_TITLE: &str = "선택한 텍스트에 댓글 달기";

pub struct WebIvars {
    /// 마지막 우클릭 자리에 텍스트 선택이 있었는지(메시지 처리기가 채운다).
    text_selection: Rc<Cell<bool>>,
}

define_class!(
    // SAFETY: WKWebView 하위 클래스. 컨텍스트 메뉴가 열리기 직전에 항목 하나를 덧붙이고, 확대·축소
    // 단축키(⌘+ · ⌘- · ⌘0)를 받는 것 외에 바꾸는 것이 없다. 나머지 처리는 super 로 넘긴다.
    #[unsafe(super(WKWebView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewWebView"]
    #[ivars = WebIvars]
    pub struct ReviewWebView;

    impl ReviewWebView {
        /// WebKit 기본 메뉴(검사 등)는 그대로 두고 위쪽에 **이 요소에 댓글 달기** 를 넣는다.
        /// 대상은 브리지가 페이지의 `contextmenu` 이벤트에서 기억한 가장 안쪽 요소다.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), willOpenMenu: menu, withEvent: event] };
            let mtm = self.mtm();
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &ns(CONTEXT_COMMENT_TITLE),
                    Some(sel!(commentOnContextTarget:)),
                    &ns(""),
                )
            };
            unsafe { item.setTarget(Some(self)) };
            menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 0);
            menu.insertItem_atIndex(&item, 0);
            if self.ivars().text_selection.get() {
                let text_item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &ns(CONTEXT_TEXT_COMMENT_TITLE),
                        Some(sel!(commentOnTextSelection:)),
                        &ns(""),
                    )
                };
                unsafe { text_item.setTarget(Some(self)) };
                menu.insertItem_atIndex(&text_item, 0);
            }
        }

        #[unsafe(method(commentOnTextSelection:))]
        fn comment_on_text_selection(&self, _sender: &NSMenuItem) {
            eval(self, &bridge_call("commentOnTextSelection", &serde_json::Value::Null));
        }

        /// 메뉴가 닫히면(항목을 골랐든 아니든) 우클릭 대상 강조를 거둔다.
        #[unsafe(method(didCloseMenu:withEvent:))]
        fn did_close_menu(&self, menu: &NSMenu, event: Option<&NSEvent>) {
            let _: () = unsafe { msg_send![super(self), didCloseMenu: menu, withEvent: event] };
            eval(self, &bridge_call("clearContextHighlight", &serde_json::Value::Null));
        }

        /// ⌘+ · ⌘- 는 페이지 확대 단계를, ⌘0 은 페이지 확대와 핀치 배율을 실제 크기로 되돌린다
        /// (Safari 와 같다). 창의 뷰들이 메뉴보다 먼저 받으므로 호스트(보드) 메뉴가 없어도 동작한다.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            // define_class 안에서는 `return` 을 쓰지 않는다(반환값을 Bool 로 바꾸는 매크로).
            self.zoom_shortcut(event)
                || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(commentOnContextTarget:))]
        fn comment_on_context_target(&self, _sender: &NSMenuItem) {
            eval(self, &bridge_call("commentOnContextTarget", &serde_json::Value::Null));
        }
    }
);

impl ReviewWebView {
    /// ⌘ 만 누른 확대·축소 키면 처리하고 `true`.
    fn zoom_shortcut(&self, event: &NSEvent) -> bool {
        let flags = event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
        let extra = NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Function;
        if !flags.contains(NSEventModifierFlags::Command) || flags.intersects(extra) {
            return false;
        }
        let Some(key) = event
            .charactersIgnoringModifiers()
            .and_then(|c| ZoomKey::from_key(&c.to_string()))
        else {
            return false;
        };
        let current = unsafe { self.pageZoom() };
        if key == ZoomKey::Reset {
            unsafe { self.setMagnification_centeredAtPoint(1.0, NSPoint::new(0.0, 0.0)) };
        }
        if let Some(zoom) = next_page_zoom(current, key) {
            unsafe { self.setPageZoom(zoom) };
            eprintln!("[html-review] 페이지 확대 {:.0}%", zoom * 100.0);
        }
        // 끝 단계에서도 키를 먹는다(메뉴의 다른 동작으로 새지 않게).
        true
    }

    /// 하위 클래스로 만든 웹뷰를 `WKWebView` 로 돌려준다(나머지 코드는 하위 클래스를 몰라도 된다).
    fn create(
        mtm: MainThreadMarker,
        frame: NSRect,
        config: &WKWebViewConfiguration,
        text_selection: Rc<Cell<bool>>,
    ) -> Retained<WKWebView> {
        let this = Self::alloc(mtm).set_ivars(WebIvars { text_selection });
        let this: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: frame, configuration: config] };
        Retained::into_super(this)
    }
}

pub struct HoverIvars {
    enter: Callback,
    exit: Callback,
}

define_class!(
    // SAFETY: NSView 하위 클래스. 추적 영역을 갱신하고 마우스 출입을 콜백으로 넘길 뿐이다.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewHoverRow"]
    #[ivars = HoverIvars]
    pub struct HoverRow;

    impl HoverRow {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            self.install_tracking();
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            (self.ivars().enter)();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            (self.ivars().exit)();
        }
    }
);

impl HoverRow {
    /// `content` 를 꽉 채워 담고, 마우스가 들어오고 나갈 때 콜백을 부르는 행.
    fn new(
        mtm: MainThreadMarker,
        content: &NSView,
        enter: Callback,
        exit: Callback,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HoverIvars { enter, exit });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.setTranslatesAutoresizingMaskIntoConstraints(false);
        pin(content, &this, 0.0);
        this.install_tracking();
        this
    }

    fn install_tracking(&self) {
        for area in self.trackingAreas().iter() {
            self.removeTrackingArea(&area);
        }
        // 하네스처럼 앱이 활성화되지 않은 창에서도 받도록 ActiveAlways.
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let owner: &AnyObject = self.as_ref();
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(owner),
                None,
            )
        };
        self.addTrackingArea(&area);
    }
}

/// 목록 행 하나의 정보(버튼 tag 가 이 배열의 인덱스다).
#[derive(Clone)]
struct RowInfo {
    id: String,
    status: String,
}

pub struct TargetIvars {
    sender: CommandSender,
    rows: Rc<RefCell<Vec<RowInfo>>>,
    files: Rc<RefCell<Vec<(PathBuf, bool)>>>,
    token: Rc<Cell<Option<u64>>>,
    picker: Option<FolderPicker>,
    panes: RefCell<Weak<PaneControl>>,
}

define_class!(
    // SAFETY: 위와 같다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewSidebarTarget"]
    #[ivars = TargetIvars]
    pub struct SidebarTarget;

    unsafe impl NSObjectProtocol for SidebarTarget {}

    impl SidebarTarget {
        #[unsafe(method(annotateClicked:))]
        fn annotate_clicked(&self, _sender: &NSButton) {
            self.send(actions::TOGGLE_ANNOTATION, Payload::Empty);
        }

        #[unsafe(method(markersClicked:))]
        fn markers_clicked(&self, _sender: &NSButton) {
            self.send(actions::TOGGLE_MARKERS, Payload::Empty);
        }

        #[unsafe(method(domTreeClicked:))]
        fn dom_tree_clicked(&self, _sender: &NSButton) {
            self.send(actions::TOGGLE_DOM_TREE, Payload::Empty);
        }

        #[unsafe(method(rowClicked:))]
        fn row_clicked(&self, sender: &NSButton) {
            if let Some(row) = self.row(sender.tag()) {
                self.send(actions::SELECT_COMMENT, Payload::Text(row.id));
            }
        }

        #[unsafe(method(resolveClicked:))]
        fn resolve_clicked(&self, sender: &NSButton) {
            let (Some(row), Some(token)) = (self.row(sender.tag()), self.ivars().token.get()) else {
                return;
            };
            let status = if row.status == "resolved" { "open" } else { "resolved" };
            let body = serde_json::json!({ "token": token, "id": row.id, "status": status });
            self.send(actions::SET_COMMENT_STATUS, Payload::Text(body.to_string()));
        }

        #[unsafe(method(deleteClicked:))]
        fn delete_clicked(&self, sender: &NSButton) {
            let (Some(row), Some(token)) = (self.row(sender.tag()), self.ivars().token.get()) else {
                return;
            };
            let body = serde_json::json!({ "token": token, "id": row.id });
            self.send(actions::DELETE_COMMENT, Payload::Text(body.to_string()));
        }

        #[unsafe(method(filterChanged:))]
        fn filter_changed(&self, sender: &NSSegmentedControl) {
            let filter = match sender.selectedSegment() {
                1 => CommentFilter::Present,
                2 => CommentFilter::Missing,
                _ => CommentFilter::All,
            };
            self.send(actions::SET_COMMENT_FILTER, Payload::Text(filter.as_str().into()));
        }

        #[unsafe(method(searchChanged:))]
        fn search_changed(&self, sender: &NSSearchField) {
            // 한글 등 조합 중(marked text)에는 검색어를 확정하지 않는다. 조합이 끝나면 다시 불린다.
            if let Some(editor) = sender.currentEditor() {
                let marked: bool = unsafe { msg_send![&*editor, hasMarkedText] };
                if marked {
                    return;
                }
            }
            self.send(actions::SET_COMMENT_SEARCH, Payload::Text(sender.stringValue().to_string()));
        }

        #[unsafe(method(pickFolderClicked:))]
        fn pick_folder_clicked(&self, _sender: &NSButton) {
            let Some(picker) = self.ivars().picker.clone() else {
                return;
            };
            let sender = self.ivars().sender.clone();
            picker(Box::new(move |path| sender(set_folder_command(&path))));
        }

        #[unsafe(method(refreshFolderClicked:))]
        fn refresh_folder_clicked(&self, _sender: &NSButton) {
            self.send(actions::REFRESH_FOLDER, Payload::Empty);
        }

        #[unsafe(method(toggleFilesClicked:))]
        fn toggle_files_clicked(&self, _sender: &NSButton) {
            self.toggle_pane(true);
        }

        #[unsafe(method(toggleCommentsClicked:))]
        fn toggle_comments_clicked(&self, _sender: &NSButton) {
            self.toggle_pane(false);
        }

        #[unsafe(method(fileClicked:))]
        fn file_clicked(&self, sender: &NSButton) {
            let file = usize::try_from(sender.tag())
                .ok()
                .and_then(|i| self.ivars().files.borrow().get(i).cloned());
            // 이미 열린 파일은 다시 읽지 않는다(페이지 세션 상태 유지).
            if let Some((path, false)) = file {
                (self.ivars().sender)(open_file_command(&path));
            }
        }
    }
);

impl SidebarTarget {
    fn new(mtm: MainThreadMarker, ivars: TargetIvars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), init] }
    }

    fn toggle_pane(&self, left: bool) {
        let panes = self.ivars().panes.borrow().upgrade();
        if let Some(p) = panes {
            p.toggle(left);
        }
    }

    fn send(&self, action: module_api::ActionId, payload: Payload) {
        (self.ivars().sender)(Command { action, payload });
    }

    fn row(&self, tag: isize) -> Option<RowInfo> {
        usize::try_from(tag)
            .ok()
            .and_then(|i| self.ivars().rows.borrow().get(i).cloned())
    }
}

pub struct DomTargetIvars {
    panel: RefCell<Weak<DomPanel>>,
}

define_class!(
    // SAFETY: 위와 같다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewDomTarget"]
    #[ivars = DomTargetIvars]
    pub struct DomTarget;

    unsafe impl NSObjectProtocol for DomTarget {}

    impl DomTarget {
        #[unsafe(method(toggleNode:))]
        fn toggle_node(&self, sender: &NSButton) {
            if let Some(panel) = self.ivars().panel.borrow().upgrade() {
                panel.toggle(sender.tag());
            }
        }

        #[unsafe(method(commentOnNode:))]
        fn comment_on_node(&self, sender: &NSMenuItem) {
            if let Some(panel) = self.ivars().panel.borrow().upgrade() {
                panel.comment_on(sender.tag());
            }
        }
    }
);

impl DomTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DomTargetIvars {
            panel: RefCell::new(Weak::new()),
        });
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// 공용 위젯(글꼴·색은 시스템 의미 값만 쓴다. DesignContext 가 생기면 여기서 바꾼다)
// ---------------------------------------------------------------------------

/// `content` 를 `container` 안에 여백 `inset` 으로 꽉 채운다.
fn pin(content: &NSView, container: &NSView, inset: f64) {
    content.setTranslatesAutoresizingMaskIntoConstraints(false);
    container.addSubview(content);
    content
        .leadingAnchor()
        .constraintEqualToAnchor_constant(&container.leadingAnchor(), inset)
        .setActive(true);
    content
        .trailingAnchor()
        .constraintEqualToAnchor_constant(&container.trailingAnchor(), -inset)
        .setActive(true);
    content
        .topAnchor()
        .constraintEqualToAnchor_constant(&container.topAnchor(), inset)
        .setActive(true);
    content
        .bottomAnchor()
        .constraintEqualToAnchor_constant(&container.bottomAnchor(), -inset)
        .setActive(true);
}

fn set_line(l: &NSTextField, text: &str, tooltip: Option<&str>) {
    l.setStringValue(&ns(text));
    l.setToolTip(tooltip.map(ns).as_deref());
}

fn caption(l: &NSTextField) {
    l.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    l.setTextColor(Some(&NSColor::secondaryLabelColor()));
}

fn section_title(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&ns(text), mtm);
    l.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
    l.setAccessibilityLabel(Some(&ns(text)));
    l
}

/// 구분선. 폭은 담는 쪽에 [`match_width`] 로 맞춘다.
fn separator(mtm: MainThreadMarker) -> Retained<NSBox> {
    let b = NSBox::new(mtm);
    b.setBoxType(NSBoxType::Separator);
    b
}

fn small_button(
    title: &str,
    target: &AnyObject,
    action: objc2::runtime::Sel,
    mtm: MainThreadMarker,
) -> Retained<NSButton> {
    let b = unsafe {
        NSButton::buttonWithTitle_target_action(&ns(title), Some(target), Some(action), mtm)
    };
    b.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    b
}

fn stack(mtm: MainThreadMarker, vertical: bool, spacing: f64) -> Retained<NSStackView> {
    let s = NSStackView::new(mtm);
    s.setOrientation(if vertical {
        NSUserInterfaceLayoutOrientation::Vertical
    } else {
        NSUserInterfaceLayoutOrientation::Horizontal
    });
    s.setAlignment(if vertical {
        NSLayoutAttribute::Leading
    } else {
        NSLayoutAttribute::CenterY
    });
    s.setSpacing(spacing);
    s
}

/// 위에서부터 쌓이는 세로 목록을 담은 스크롤 뷰. 너비는 담는 쪽(분할 뷰·스택)이 정한다.
fn scroll_list(mtm: MainThreadMarker) -> (Retained<NSScrollView>, Retained<NSStackView>) {
    let list = stack(mtm, true, 6.0);
    let document = FlippedView::new(mtm);
    document.setTranslatesAutoresizingMaskIntoConstraints(false);
    pin(&list, &document, 0.0);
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
    (scroll, list)
}

fn clear(list: &NSStackView) {
    for v in list.arrangedSubviews().iter() {
        list.removeArrangedSubview(&v);
        v.removeFromSuperview();
    }
}

fn as_view<T: AsRef<NSView>>(v: &T) -> &NSView {
    v.as_ref()
}

// ---------------------------------------------------------------------------
// DOM 트리 패널(뷰 안의 표시 상태)
// ---------------------------------------------------------------------------

pub struct DomPanel {
    mtm: MainThreadMarker,
    web: Retained<WKWebView>,
    section: Retained<NSStackView>,
    status: Retained<NSTextField>,
    list: Retained<NSStackView>,
    target: Retained<DomTarget>,
    /// 지금 열린 문서 토큰. 다른 문서의 늦은 트리는 버린다.
    token: Cell<Option<u64>>,
    tree: RefCell<Option<DomTree>>,
    /// 사용자가 펼치거나 접은 노드(기본값을 뒤집은 것만).
    toggled: RefCell<HashSet<String>>,
    /// 화면의 행 순서대로 노드 ID(버튼·메뉴 tag 가 인덱스).
    rows: RefCell<Vec<String>>,
}

impl DomPanel {
    fn new(mtm: MainThreadMarker, web: Retained<WKWebView>, fit: &Fit) -> Rc<Self> {
        let section = stack(mtm, true, 6.0);
        section.setDistribution(NSStackViewDistribution::Fill);
        section.setEdgeInsets(NSEdgeInsets {
            top: 8.0,
            left: INSET,
            bottom: INSET,
            right: INSET,
        });
        let title = section_title("DOM 트리", mtm);
        let status = fit.wrapping(
            "행 위에 마우스: 요소 강조 · 우클릭: 댓글 달기",
            2.0 * INSET,
            false,
            mtm,
        );
        caption(&status);
        let (scroll, list) = scroll_list(mtm);
        list.setSpacing(0.0);
        scroll
            .heightAnchor()
            .constraintGreaterThanOrEqualToConstant(80.0)
            .setActive(true);
        scroll
            .setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Vertical);
        scroll.setAccessibilityLabel(Some(&ns("DOM 트리")));
        section.addArrangedSubview(&title);
        section.addArrangedSubview(&status);
        section.addArrangedSubview(&scroll);
        scroll
            .widthAnchor()
            .constraintEqualToAnchor_constant(&section.widthAnchor(), -2.0 * INSET)
            .setActive(true);
        section.setHidden(true);
        let target = DomTarget::new(mtm);
        let panel = Rc::new(Self {
            mtm,
            web,
            section,
            status,
            list,
            target,
            token: Cell::new(None),
            tree: RefCell::new(None),
            toggled: RefCell::new(HashSet::new()),
            rows: RefCell::new(Vec::new()),
        });
        *panel.target.ivars().panel.borrow_mut() = Rc::downgrade(&panel);
        panel
    }

    /// 새 문서: 이전 트리를 버린다.
    fn reset(&self, token: Option<u64>) {
        self.token.set(token);
        *self.tree.borrow_mut() = None;
        self.toggled.borrow_mut().clear();
        self.render();
    }

    fn receive(&self, tree: DomTree) {
        if self.token.get() != Some(tree.token) {
            return;
        }
        *self.tree.borrow_mut() = Some(tree);
        self.render();
    }

    /// 기본은 깊이 2 미만을 펼친 상태. 사용자가 누른 노드는 그 반대.
    fn expanded(&self, id: &str, depth: usize) -> bool {
        (depth < 2) != self.toggled.borrow().contains(id)
    }

    fn row_id(&self, tag: isize) -> Option<String> {
        usize::try_from(tag)
            .ok()
            .and_then(|i| self.rows.borrow().get(i).cloned())
    }

    fn toggle(&self, tag: isize) {
        let Some(id) = self.row_id(tag) else {
            return;
        };
        {
            let mut t = self.toggled.borrow_mut();
            if !t.remove(&id) {
                t.insert(id);
            }
        }
        self.render();
    }

    fn comment_on(&self, tag: isize) {
        if let Some(id) = self.row_id(tag) {
            eval(
                &self.web,
                &bridge_call("commentOnNode", &serde_json::json!(id)),
            );
        }
    }

    fn render(&self) {
        let mtm = self.mtm;
        clear(&self.list);
        let tree = self.tree.borrow();
        let Some(tree) = tree.as_ref() else {
            self.status
                .setStringValue(&ns(if self.token.get().is_some() {
                    "DOM 트리를 읽는 중…"
                } else {
                    "열린 파일이 없습니다."
                }));
            self.rows.borrow_mut().clear();
            return;
        };
        let target: &AnyObject = self.target.as_ref();
        // 부모가 먼저 오므로 한 번 훑어 보이는 노드를 정한다.
        let mut open: HashMap<&str, bool> = HashMap::new();
        let mut rows = Vec::new();
        let mut capped = false;
        for node in &tree.nodes {
            let visible =
                node.parent.is_empty() || open.get(node.parent.as_str()).copied().unwrap_or(false);
            let expanded = visible && self.expanded(&node.id, node.depth);
            open.insert(node.id.as_str(), expanded);
            if !visible {
                continue;
            }
            if rows.len() >= MAX_TREE_ROWS {
                capped = true;
                break;
            }
            let index = rows.len();
            rows.push(node.id.clone());

            let row_line = stack(mtm, false, 2.0);
            let indent = NSView::new(mtm);
            indent.setTranslatesAutoresizingMaskIntoConstraints(false);
            indent
                .widthAnchor()
                .constraintEqualToConstant(12.0 * node.depth as f64)
                .setActive(true);
            row_line.addArrangedSubview(&indent);
            let disclosure = small_button(
                if node.children == 0 {
                    " "
                } else if expanded {
                    "▾"
                } else {
                    "▸"
                },
                target,
                sel!(toggleNode:),
                mtm,
            );
            disclosure.setBordered(false);
            disclosure
                .widthAnchor()
                .constraintEqualToConstant(14.0)
                .setActive(true);
            disclosure.setEnabled(node.children > 0);
            disclosure.setTag(index as isize);
            disclosure.setAccessibilityLabel(Some(&ns(if expanded {
                "접기"
            } else {
                "펼치기"
            })));
            row_line.addArrangedSubview(&disclosure);
            let text = NSTextField::labelWithString(&ns(&node.label()), mtm);
            text.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.0, 0.0)));
            text.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            // 긴 줄이 사이드바를 넓히지 않고 말줄임되게 한다(너비는 사용자가 정한다).
            text.setContentCompressionResistancePriority_forOrientation(
                1.0,
                NSLayoutConstraintOrientation::Horizontal,
            );
            if !node.key.is_empty() {
                text.setTextColor(Some(&NSColor::systemGreenColor()));
            }
            row_line.addArrangedSubview(&text);

            let menu = NSMenu::new(mtm);
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &ns("이 요소에 댓글 달기"),
                    Some(sel!(commentOnNode:)),
                    &ns(""),
                )
            };
            unsafe { item.setTarget(Some(target)) };
            item.setTag(index as isize);
            menu.addItem(&item);

            let web_in = self.web.clone();
            let web_out = self.web.clone();
            let id = node.id.clone();
            let row = HoverRow::new(
                mtm,
                &row_line,
                Box::new(move || {
                    eval(&web_in, &bridge_call("inspectNode", &serde_json::json!(id)))
                }),
                Box::new(move || {
                    eval(
                        &web_out,
                        &bridge_call("inspectNode", &serde_json::Value::Null),
                    )
                }),
            );
            // SAFETY: 메뉴 항목의 대상(DomTarget)은 패널이 소유하며 행보다 오래 산다.
            unsafe {
                row.setMenu(Some(&menu));
                text.setMenu(Some(&menu));
            }
            self.list.addArrangedSubview(&row);
        }
        let mut status = format!("노드 {}개", tree.nodes.len());
        if tree.truncated {
            status.push_str(" (큰 문서라 앞부분만 받음)");
        }
        if capped {
            status.push_str(&format!(" · 펼친 행이 많아 앞 {MAX_TREE_ROWS}행만 표시"));
        }
        status.push_str(" · 행 위에 마우스: 요소 강조 · 우클릭: 댓글 달기");
        self.status.setStringValue(&ns(&status));
        *self.rows.borrow_mut() = rows;
    }
}

// ---------------------------------------------------------------------------
// 뷰 팩터리와 표면
// ---------------------------------------------------------------------------

/// `(mac-html-review, main)` 의 뷰 팩터리.
#[derive(Default)]
pub struct HtmlReviewViewFactory {
    pub identity: Identity,
    /// 셸이 주는 폴더 선택기. 없으면 좌측 사이드바의 "폴더 선택" 을 끈다.
    pub folder_picker: Option<FolderPicker>,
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
        Box::new(HtmlReviewSurface::new(
            mtm,
            sender,
            self.identity.clone(),
            self.folder_picker.clone(),
        ))
    }
}

/// 우측 사이드바(댓글).
struct CommentSide {
    root: Retained<NSView>,
    annotate: Retained<NSButton>,
    markers: Retained<NSButton>,
    dom_button: Retained<NSButton>,
    doc_name: Retained<NSTextField>,
    doc_detail: Retained<NSTextField>,
    error: Retained<NSTextField>,
    filter: Retained<NSSegmentedControl>,
    search: Retained<NSSearchField>,
    result: Retained<NSTextField>,
    list: Retained<NSStackView>,
    list_scroll: Retained<NSScrollView>,
    /// 댓글 목록과 DOM 트리를 위아래로 나누는 분할 뷰.
    split: Retained<ResizableSplit>,
}

/// 좌측 사이드바(파일).
struct FileSide {
    root: Retained<NSStackView>,
    refresh: Retained<NSButton>,
    folder_name: Retained<NSTextField>,
    folder_path: Retained<NSTextField>,
    status: Retained<NSTextField>,
    list: Retained<NSStackView>,
}

pub struct HtmlReviewSurface {
    mtm: MainThreadMarker,
    root: Retained<ResizableSplit>,
    web: Retained<WKWebView>,
    content: Retained<WKUserContentController>,
    /// 우측: 댓글.
    comment_side: CommentSide,
    /// 좌측: 폴더·파일.
    file_side: FileSide,
    target: Retained<SidebarTarget>,
    rows: Rc<RefCell<Vec<RowInfo>>>,
    files: Rc<RefCell<Vec<(PathBuf, bool)>>>,
    token: Rc<Cell<Option<u64>>>,
    dom: Rc<DomPanel>,
    identity: Identity,
    loaded_token: Option<u64>,
    revision: Option<u64>,
    selected: Option<String>,
    /// 페이지에 마지막으로 적용한 값들.
    applied_markers_visible: bool,
    applied_request: Option<u64>,
    applied_dom_tree: bool,
    applied_records_sync: u64,
    /// 사이드바 너비·접힘과 목록/트리 비율.
    panes: Rc<PaneControl>,
}

impl HtmlReviewSurface {
    pub fn new(
        mtm: MainThreadMarker,
        sender: CommandSender,
        identity: Identity,
        picker: Option<FolderPicker>,
    ) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1400.0, 860.0));

        // 웹뷰
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        let content = unsafe { config.userContentController() };
        let text_selection = Rc::new(Cell::new(false));
        let web = ReviewWebView::create(mtm, frame, &config, text_selection.clone());
        unsafe { web.setInspectable(true) };
        // 트랙패드 핀치·두 손가락 두 번 탭으로 화면 배율을 바꾼다(⌘0 으로 되돌림).
        unsafe { web.setAllowsMagnification(true) };
        web.setAccessibilityLabel(Some(&ns("HTML 문서")));
        let left_fit = Fit::new(PaneLayout::LEFT_DEFAULT);
        let right_fit = Fit::new(PaneLayout::RIGHT_DEFAULT);
        let dom = DomPanel::new(mtm, web.clone(), &right_fit);
        let dom_sink: Rc<dyn Fn(DomTree)> = {
            let dom = Rc::downgrade(&dom);
            Rc::new(move |tree: DomTree| {
                if let Some(d) = dom.upgrade() {
                    d.receive(tree);
                }
            })
        };
        let handler = MessageHandler::new(mtm, sender.clone(), dom_sink, text_selection);
        unsafe {
            content.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                &ns(MESSAGE_HANDLER_NAME),
            )
        };

        let rows = Rc::new(RefCell::new(Vec::new()));
        let files = Rc::new(RefCell::new(Vec::new()));
        let token = Rc::new(Cell::new(None));
        let has_picker = picker.is_some();
        let target = SidebarTarget::new(
            mtm,
            TargetIvars {
                sender: sender.clone(),
                rows: rows.clone(),
                files: files.clone(),
                token: token.clone(),
                picker,
                panes: RefCell::new(Weak::new()),
            },
        );
        let comment_side = Self::build_comment_side(mtm, target.as_ref(), &dom, &right_fit);
        let file_side = Self::build_file_side(mtm, target.as_ref(), has_picker, &left_fit);
        let (center, left_button, right_button) = Self::build_center(mtm, target.as_ref(), &web);

        // 분할선을 끌어 사이드바 너비를 바꾸고, 두 번 클릭하면 기본 너비로 되돌린다.
        let root = ResizableSplit::new(mtm, frame, true);
        root.addArrangedSubview(&file_side.root);
        root.addArrangedSubview(&center);
        root.addArrangedSubview(&comment_side.root);
        let panes = PaneControl::new(
            PaneParts {
                root: root.clone(),
                inner: comment_side.split.clone(),
                left: Retained::into_super(file_side.root.clone()),
                right: comment_side.root.clone(),
                list: comment_side.list_scroll.clone(),
                left_button,
                right_button,
                left_fit,
                right_fit,
            },
            sender,
        );
        *target.ivars().panes.borrow_mut() = Rc::downgrade(&panes);

        Self {
            mtm,
            root,
            web,
            content,
            comment_side,
            file_side,
            target,
            rows,
            files,
            token,
            dom,
            identity,
            loaded_token: None,
            revision: None,
            selected: None,
            applied_markers_visible: true,
            applied_request: None,
            applied_dom_tree: false,
            applied_records_sync: 0,
            panes,
        }
    }

    /// 가운데 칸: 사이드바 접기·펼치기 막대 아래 웹뷰. 웹뷰가 너무 좁아지지 않게 최소 폭을 둔다.
    fn build_center(
        mtm: MainThreadMarker,
        t: &AnyObject,
        web: &WKWebView,
    ) -> (Retained<NSView>, Retained<NSButton>, Retained<NSButton>) {
        let toggle = |title: &str, action| {
            let b = small_button(title, t, action, mtm);
            b.setButtonType(NSButtonType::PushOnPushOff);
            b.setState(NSControlStateValueOn);
            b
        };
        let left = toggle("◧ 파일", sel!(toggleFilesClicked:));
        let right = toggle("댓글 ◨", sel!(toggleCommentsClicked:));
        let bar = stack(mtm, false, 8.0);
        bar.setEdgeInsets(NSEdgeInsets {
            top: 4.0,
            left: 8.0,
            bottom: 4.0,
            right: 8.0,
        });
        bar.addView_inGravity(&left, NSStackViewGravity::Leading);
        bar.addView_inGravity(&right, NSStackViewGravity::Trailing);
        let center = NSView::new(mtm);
        center.setTranslatesAutoresizingMaskIntoConstraints(false);
        bar.setTranslatesAutoresizingMaskIntoConstraints(false);
        web.setTranslatesAutoresizingMaskIntoConstraints(false);
        center.addSubview(&bar);
        center.addSubview(web);
        for v in [as_view(&bar), as_view(web)] {
            v.leadingAnchor()
                .constraintEqualToAnchor(&center.leadingAnchor())
                .setActive(true);
            v.trailingAnchor()
                .constraintEqualToAnchor(&center.trailingAnchor())
                .setActive(true);
        }
        bar.topAnchor()
            .constraintEqualToAnchor(&center.topAnchor())
            .setActive(true);
        web.topAnchor()
            .constraintEqualToAnchor(&bar.bottomAnchor())
            .setActive(true);
        web.bottomAnchor()
            .constraintEqualToAnchor(&center.bottomAnchor())
            .setActive(true);
        // 모듈의 필수 최소 폭은 이 웹뷰 칸 하나다(사이드바는 폭이 모자라면 줄거나 접힌다). 호스트는
        // 이 값을 fittingSize 로 재어 창 최소 크기에 반영한다.
        center
            .widthAnchor()
            .constraintGreaterThanOrEqualToConstant(PaneLayout::WEB_MIN)
            .setActive(true);
        (center, left, right)
    }

    fn build_comment_side(
        mtm: MainThreadMarker,
        t: &AnyObject,
        dom: &DomPanel,
        fit: &Fit,
    ) -> CommentSide {
        let side = 2.0 * INSET;

        // 조작
        let annotate = small_button("＋ 새 댓글", t, sel!(annotateClicked:), mtm);
        // 누름 상태로 주석 모드를 보인다(상태는 update 가 모듈 값으로 덮어쓴다).
        annotate.setButtonType(NSButtonType::PushOnPushOff);
        annotate.setToolTip(Some(&ns(
            "페이지에서 요소를 클릭해 댓글을 답니다. Esc 로 취소",
        )));
        let markers = small_button("핀 숨기기", t, sel!(markersClicked:), mtm);
        let dom_button = small_button("DOM 트리", t, sel!(domTreeClicked:), mtm);
        dom_button.setButtonType(NSButtonType::PushOnPushOff);
        dom_button.setToolTip(Some(&ns("댓글 목록 아래에 페이지의 DOM 트리를 보입니다")));
        let controls = stack(mtm, false, 8.0);
        controls.addArrangedSubview(&annotate);
        controls.addArrangedSubview(&markers);
        controls.addArrangedSubview(&dom_button);
        let hint = fit.wrapping(
            "새 댓글: 페이지에서 요소를 클릭(드래그하면 영역) · Esc 로 취소",
            side,
            false,
            mtm,
        );
        caption(&hint);

        // 현재 파일
        let doc_name = fit.line(
            "열린 파일 없음",
            side,
            NSLineBreakMode::ByTruncatingMiddle,
            false,
            mtm,
        );
        doc_name.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        let doc_detail = fit.wrapping("", side, false, mtm);
        caption(&doc_detail);
        let error = fit.wrapping("", side, false, mtm);
        error.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        error.setTextColor(Some(&NSColor::systemRedColor()));
        error.setHidden(true);

        // 필터·검색
        let labels = NSArray::from_retained_slice(&[ns("전체"), ns("대상 있음"), ns("대상 없음")]);
        let filter = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &labels,
                NSSegmentSwitchTracking::SelectOne,
                Some(t),
                Some(sel!(filterChanged:)),
                mtm,
            )
        };
        filter.setSelectedSegment(0);
        filter.setAccessibilityLabel(Some(&ns("댓글 필터")));
        let search = NSSearchField::new(mtm);
        search.setPlaceholderString(Some(&ns("댓글·답글·대상 검색")));
        search.setAccessibilityLabel(Some(&ns("댓글 검색")));
        unsafe {
            search.setTarget(Some(t));
            search.setAction(Some(sel!(searchChanged:)));
        }
        let result = fit.line("", side, NSLineBreakMode::ByTruncatingTail, false, mtm);
        caption(&result);

        let top = stack(mtm, true, 8.0);
        top.setEdgeInsets(NSEdgeInsets {
            top: INSET,
            left: INSET,
            bottom: 8.0,
            right: INSET,
        });
        top.setSpacing(6.0);
        let title = NSTextField::labelWithString(&ns("댓글"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        let sep1 = separator(mtm);
        let sep2 = separator(mtm);
        for v in [
            as_view(&title),
            as_view(&controls),
            as_view(&hint),
            as_view(&sep1),
            as_view(&doc_name),
            as_view(&doc_detail),
            as_view(&error),
            as_view(&sep2),
            as_view(&filter),
            as_view(&search),
            as_view(&result),
        ] {
            top.addArrangedSubview(v);
        }
        top.setCustomSpacing_afterView(10.0, &hint);
        top.setCustomSpacing_afterView(10.0, &error);
        for v in [as_view(&sep1), as_view(&sep2), as_view(&search)] {
            match_width(v, &top, side);
        }

        // 목록(위)과 DOM 트리(아래)를 나누는 분할 뷰. 트리를 끄면 아래 칸을 숨겨 목록이 전체를 쓴다.
        let (scroll, list) = scroll_list(mtm);
        list.setSpacing(10.0);
        list.setEdgeInsets(NSEdgeInsets {
            top: 4.0,
            left: INSET,
            bottom: INSET,
            right: INSET,
        });
        scroll.setAccessibilityLabel(Some(&ns("댓글 목록")));
        scroll
            .heightAnchor()
            .constraintGreaterThanOrEqualToConstant(120.0)
            .setActive(true);
        // 경계를 끌면 비율을 기록하고, 두 번 클릭하면 기본 비율로 되돌린다(`PaneControl`).
        let split = ResizableSplit::new(mtm, NSRect::ZERO, false);
        split.addArrangedSubview(&scroll);
        split.addArrangedSubview(&dom.section);

        let root = NSView::new(mtm);
        root.setTranslatesAutoresizingMaskIntoConstraints(false);
        top.setTranslatesAutoresizingMaskIntoConstraints(false);
        split.setTranslatesAutoresizingMaskIntoConstraints(false);
        root.addSubview(&top);
        root.addSubview(&split);
        for v in [as_view(&top), as_view(&split)] {
            v.leadingAnchor()
                .constraintEqualToAnchor(&root.leadingAnchor())
                .setActive(true);
            v.trailingAnchor()
                .constraintEqualToAnchor(&root.trailingAnchor())
                .setActive(true);
        }
        top.topAnchor()
            .constraintEqualToAnchor(&root.topAnchor())
            .setActive(true);
        split
            .topAnchor()
            .constraintEqualToAnchor(&top.bottomAnchor())
            .setActive(true);
        split
            .bottomAnchor()
            .constraintEqualToAnchor(&root.bottomAnchor())
            .setActive(true);
        root.setAccessibilityLabel(Some(&ns("댓글 사이드바")));

        CommentSide {
            root,
            annotate,
            markers,
            dom_button,
            doc_name,
            doc_detail,
            error,
            filter,
            search,
            result,
            list,
            list_scroll: scroll,
            split,
        }
    }

    fn build_file_side(
        mtm: MainThreadMarker,
        t: &AnyObject,
        has_picker: bool,
        fit: &Fit,
    ) -> FileSide {
        let side = 2.0 * INSET;
        let title = NSTextField::labelWithString(&ns("파일"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        let pick = small_button("폴더 선택…", t, sel!(pickFolderClicked:), mtm);
        pick.setEnabled(has_picker);
        pick.setToolTip(Some(&ns(if has_picker {
            "HTML 파일이 있는 폴더를 고릅니다(하위 폴더 포함)"
        } else {
            "셸이 폴더 선택을 제공하지 않습니다"
        })));
        let refresh = small_button("새로고침", t, sel!(refreshFolderClicked:), mtm);
        refresh.setToolTip(Some(&ns(
            "폴더를 다시 훑어 추가·삭제된 파일과 댓글 수를 반영합니다",
        )));
        let buttons = stack(mtm, false, 8.0);
        buttons.addArrangedSubview(&pick);
        buttons.addArrangedSubview(&refresh);
        let folder_name = fit.line("", side, NSLineBreakMode::ByTruncatingMiddle, false, mtm);
        folder_name.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        let folder_path = fit.line("", side, NSLineBreakMode::ByTruncatingMiddle, false, mtm);
        caption(&folder_path);
        let status = fit.wrapping("", side, false, mtm);
        caption(&status);

        let (scroll, list) = scroll_list(mtm);
        list.setSpacing(8.0);
        scroll.setAccessibilityLabel(Some(&ns("HTML 파일 목록")));
        scroll
            .setContentHuggingPriority_forOrientation(1.0, NSLayoutConstraintOrientation::Vertical);

        let root = stack(mtm, true, 6.0);
        root.setDistribution(NSStackViewDistribution::Fill);
        root.setEdgeInsets(NSEdgeInsets {
            top: INSET,
            left: INSET,
            bottom: INSET,
            right: INSET,
        });
        let sep = separator(mtm);
        for v in [
            as_view(&title),
            as_view(&buttons),
            as_view(&folder_name),
            as_view(&folder_path),
            as_view(&status),
            as_view(&sep),
            as_view(&scroll),
        ] {
            root.addArrangedSubview(v);
        }
        match_width(&sep, &root, side);
        match_width(&scroll, &root, side);
        root.setAccessibilityLabel(Some(&ns("파일 사이드바")));
        FileSide {
            root,
            refresh,
            folder_name,
            folder_path,
            status,
            list,
        }
    }

    /// 문서를 웹뷰에 연다. 주입 스크립트를 이 문서의 것으로 바꾼 뒤 읽는다.
    fn load_document(&self, state: &html_review::DocumentView, s: &HtmlReviewViewState) {
        let mtm = self.mtm;
        let script = |source: &str, at: WKUserScriptInjectionTime| unsafe {
            WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &ns(source),
                at,
                true,
            )
        };
        unsafe {
            self.content.removeAllUserScripts();
            self.content.addUserScript(&script(
                &init_script(state, &self.identity, s.markers_visible, s.show_dom_tree),
                WKUserScriptInjectionTime::AtDocumentStart,
            ));
            self.content.addUserScript(&script(
                SITEPING_WIDGET_JS,
                WKUserScriptInjectionTime::AtDocumentEnd,
            ));
            self.content
                .addUserScript(&script(BRIDGE_JS, WKUserScriptInjectionTime::AtDocumentEnd));
        }
        let file = NSURL::fileURLWithPath(&ns(&state.path.to_string_lossy()));
        let dir = state.path.parent().unwrap_or(Path::new("/"));
        let dir = NSURL::fileURLWithPath_isDirectory(&ns(&dir.to_string_lossy()), true);
        unsafe { self.web.loadFileURL_allowingReadAccessToURL(&file, &dir) };
    }

    fn unload(&self) {
        unsafe {
            self.content.removeAllUserScripts();
            self.web
                .loadHTMLString_baseURL(&ns("<html><body></body></html>"), None);
        }
    }

    fn render_controls(&self, s: &HtmlReviewViewState) {
        let l = &self.comment_side;
        let open = s.document.is_some();
        for b in [&l.annotate, &l.markers, &l.dom_button] {
            b.setEnabled(open);
        }
        let (title, state) = if s.annotating {
            ("✕ 선택 취소 (Esc)", NSControlStateValueOn)
        } else {
            ("＋ 새 댓글", NSControlStateValueOff)
        };
        l.annotate.setTitle(&ns(title));
        l.annotate.setState(state);
        l.markers.setTitle(&ns(if s.markers_visible {
            "핀 숨기기"
        } else {
            "핀 표시"
        }));
        l.dom_button.setState(if s.show_dom_tree {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        let segments = [
            format!("전체 {}", s.total_count),
            format!("대상 있음 {}", s.present_count),
            format!("대상 없음 {}", s.missing_count),
        ];
        for (i, text) in segments.iter().enumerate() {
            l.filter.setLabel_forSegment(&ns(text), i as isize);
            l.filter.setWidth_forSegment(0.0, i as isize);
        }
        l.filter.setSelectedSegment(match s.filter {
            CommentFilter::All => 0,
            CommentFilter::Present => 1,
            CommentFilter::Missing => 2,
        });
        l.filter.setEnabled(open);
        l.search.setEnabled(open);
        // 검색어는 사용자가 치는 칸이 원천이다. 편집 중이 아닐 때만 모듈 값으로 맞춘다.
        let typed = l.search.stringValue().to_string();
        if typed.trim() != s.search && l.search.currentEditor().is_none() {
            l.search.setStringValue(&ns(&s.search));
        }
    }

    fn render_header(&self, s: &HtmlReviewViewState) {
        let l = &self.comment_side;
        match &s.document {
            Some(d) => {
                let name = d
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| d.path.display().to_string());
                set_line(&l.doc_name, &name, Some(&d.path.display().to_string()));
                let mut detail = format!(
                    "댓글 {}개 · 대상 요소 없음 {}개\n저장: {}",
                    s.total_count, s.missing_count, d.store_kind
                );
                if s.loading {
                    detail.push_str("\n다른 파일을 여는 중…");
                }
                l.doc_detail.setStringValue(&ns(&detail));
                l.doc_detail
                    .setToolTip(Some(&ns(&d.store_location.display().to_string())));
            }
            None => {
                set_line(
                    &l.doc_name,
                    if s.loading {
                        "여는 중…"
                    } else {
                        "열린 파일 없음"
                    },
                    None,
                );
                l.doc_detail.setStringValue(&ns(if s.loading {
                    ""
                } else {
                    "왼쪽에서 폴더를 고르고 HTML 파일을 선택하세요."
                }));
                l.doc_detail.setToolTip(None);
            }
        }
        match &s.error {
            Some(e) => {
                l.error.setStringValue(&ns(&format!("⚠ {e}")));
                l.error.setHidden(false);
            }
            None => l.error.setHidden(true),
        }
    }

    fn render_list(&self, s: &HtmlReviewViewState) {
        let mtm = self.mtm;
        let l = &self.comment_side;
        let filtered = s.filter != CommentFilter::All || !s.search.is_empty();
        let result = if s.document.is_none() {
            String::new()
        } else if s.comments.is_empty() && s.total_count > 0 {
            "조건에 맞는 댓글이 없습니다.".to_string()
        } else if filtered {
            format!("{}개 표시 (전체 {}개)", s.comments.len(), s.total_count)
        } else {
            "정렬: 대상 요소의 문서 순서 · 대상 없음은 아래".to_string()
        };
        l.result.setStringValue(&ns(&result));

        clear(&l.list);
        let fit = &self.panes.right_fit;
        fit.clear_transient();
        let t: &AnyObject = self.target.as_ref();
        // 왼쪽 버튼 칸(72)과 간격을 뺀 글 칸.
        let text_offset = 2.0 * INSET + LIST_EXTRA + 84.0;
        let mut infos = Vec::with_capacity(s.comments.len());
        for (i, row) in s.comments.iter().enumerate() {
            infos.push(RowInfo {
                id: row.id.clone(),
                status: row.status.clone(),
            });
            let selected = s.selected.as_deref() == Some(row.id.as_str());
            let resolved = row.status == "resolved";

            // 본문(최대 3줄) + 대상(한 줄) + 상태·작성자·답글 + 앵커 상태 + 검색 일치.
            let message = NSTextField::wrappingLabelWithString(
                &ns(&format!(
                    "{}{}",
                    if selected { "▶ " } else { "" },
                    row.message
                )),
                mtm,
            );
            fit.wrap_label(&message, text_offset, true);
            message.setMaximumNumberOfLines(3);
            if let Some(cell) = message.cell() {
                cell.setTruncatesLastVisibleLine(true);
            }
            message.setToolTip(Some(&ns(&row.message)));
            let target_line = fit.line(
                &row.target,
                text_offset,
                NSLineBreakMode::ByTruncatingTail,
                true,
                mtm,
            );
            caption(&target_line);
            target_line.setToolTip(Some(&ns(&row.target)));
            let anchor = match row.anchor_status {
                AnchorStatus::Missing if row.target_missing => "⚠ 대상 요소 없음",
                AnchorStatus::Missing => "",
                AnchorStatus::Hidden => "대상 요소 숨김(크기 없음)",
                AnchorStatus::Present => "대상 요소 있음",
                AnchorStatus::Unknown => "위치 확인 전",
            };
            let mut meta = format!(
                "{} · {} · 답글 {}",
                if resolved { "해결됨" } else { "열림" },
                row.author,
                row.reply_count
            );
            if !anchor.is_empty() {
                meta.push_str(&format!("\n{anchor}"));
            }
            if !row.matched.is_empty() {
                meta.push_str(&format!("\n일치: {}", row.matched.join("·")));
            }
            let meta_label = fit.wrapping(&meta, text_offset, true, mtm);
            caption(&meta_label);
            if row.target_missing {
                message.setTextColor(Some(&NSColor::systemRedColor()));
                meta_label.setTextColor(Some(&NSColor::systemRedColor()));
            } else if resolved {
                message.setTextColor(Some(&NSColor::secondaryLabelColor()));
            }
            let texts = stack(mtm, true, 2.0);
            texts.addArrangedSubview(&message);
            texts.addArrangedSubview(&target_line);
            texts.addArrangedSubview(&meta_label);

            let buttons = stack(mtm, true, 2.0);
            for (title, action, what) in [
                ("보기", sel!(rowClicked:), "보기"),
                (
                    if resolved { "다시 열기" } else { "해결" },
                    sel!(resolveClicked:),
                    if resolved { "다시 열기" } else { "해결" },
                ),
                ("삭제", sel!(deleteClicked:), "삭제"),
            ] {
                let b = small_button(title, t, action, mtm);
                b.setTag(i as isize);
                b.setAccessibilityLabel(Some(&ns(&format!("{what}: {}", row.message))));
                b.widthAnchor()
                    .constraintEqualToConstant(72.0)
                    .setActive(true);
                buttons.addArrangedSubview(&b);
            }
            let row_line = stack(mtm, false, 8.0);
            row_line.setAlignment(NSLayoutAttribute::Top);
            row_line.addArrangedSubview(&buttons);
            row_line.addArrangedSubview(&texts);

            // hover: 대상 요소를 페이지에서 강조한다(대상 요소 없음은 강조하지 않음).
            let missing = row.anchor_status == AnchorStatus::Missing;
            let web_in = self.web.clone();
            let web_out = self.web.clone();
            let id = row.id.clone();
            let hover = HoverRow::new(
                mtm,
                &row_line,
                Box::new(move || {
                    if !missing {
                        eval(
                            &web_in,
                            &bridge_call("inspectComment", &serde_json::json!(id)),
                        );
                    }
                }),
                Box::new(move || {
                    eval(
                        &web_out,
                        &bridge_call("inspectComment", &serde_json::Value::Null),
                    )
                }),
            );
            l.list.addArrangedSubview(&hover);
        }
        let empty = match &s.document {
            None => Some("열린 파일이 없습니다."),
            Some(_) if s.total_count == 0 => Some(
                "아직 댓글이 없습니다. 위의 \"새 댓글\" 을 누르고 페이지에서 요소를 클릭하세요.",
            ),
            _ => None,
        };
        if let Some(text) = empty {
            let hint = fit.wrapping(text, 2.0 * INSET + LIST_EXTRA, true, mtm);
            caption(&hint);
            l.list.addArrangedSubview(&hint);
        }
        *self.rows.borrow_mut() = infos;
    }

    fn render_files(&self, s: &HtmlReviewViewState) {
        let mtm = self.mtm;
        let r = &self.file_side;
        clear(&r.list);
        let fit = &self.panes.left_fit;
        fit.clear_transient();
        let side = 2.0 * INSET;
        let mut files = Vec::new();
        match &s.folder {
            None => {
                set_line(&r.folder_name, "폴더를 고르지 않았습니다", None);
                set_line(&r.folder_path, "", None);
                r.status.setStringValue(&ns(
                    "\"폴더 선택…\" 으로 폴더를 고르면 그 안(하위 폴더 포함)의 HTML 파일이 여기에 나옵니다.",
                ));
                r.status.setTextColor(Some(&NSColor::secondaryLabelColor()));
                r.refresh.setEnabled(false);
            }
            Some(f) => {
                let name = f
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| f.path.display().to_string());
                let full = f.path.display().to_string();
                set_line(&r.folder_name, &name, Some(&full));
                set_line(&r.folder_path, &full, Some(&full));
                r.refresh.setEnabled(!f.scanning);
                let (status, is_error) = if let Some(e) = &f.error {
                    (format!("⚠ {e}"), true)
                } else if f.scanning && f.files.is_empty() {
                    ("폴더를 훑는 중…".to_string(), false)
                } else if f.files.is_empty() {
                    ("이 폴더에는 HTML 파일이 없습니다.".to_string(), false)
                } else {
                    let mut t = format!("HTML 파일 {}개", f.files.len());
                    if f.truncated {
                        t.push_str(" (상한에 걸려 일부만 표시)");
                    }
                    if f.scanning {
                        t.push_str(" · 갱신 중…");
                    }
                    (t, false)
                };
                r.status.setStringValue(&ns(&status));
                let color = if is_error {
                    NSColor::systemRedColor()
                } else {
                    NSColor::secondaryLabelColor()
                };
                r.status.setTextColor(Some(&color));
                let t: &AnyObject = self.target.as_ref();
                for (i, file) in f.files.iter().enumerate() {
                    files.push((file.path.clone(), file.open));
                    let (dir, name) = match file.relative.rsplit_once('/') {
                        Some((d, n)) => (format!("{d}/"), n.to_string()),
                        None => (String::new(), file.relative.clone()),
                    };
                    let button = small_button(
                        &format!("{}{name}", if file.open { "● " } else { "" }),
                        t,
                        sel!(fileClicked:),
                        mtm,
                    );
                    button.setBordered(false);
                    button.setAlignment(NSTextAlignment::Left);
                    button.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
                    button.setTag(i as isize);
                    let font = if file.open {
                        NSFont::boldSystemFontOfSize(12.0)
                    } else {
                        NSFont::systemFontOfSize(12.0)
                    };
                    button.setFont(Some(&font));
                    if file.open {
                        button.setContentTintColor(Some(&NSColor::controlAccentColor()));
                    }
                    button.setToolTip(Some(&ns(&file.relative)));
                    button.setAccessibilityLabel(Some(&ns(&if file.open {
                        format!("열린 파일: {}", file.relative)
                    } else {
                        format!("파일 열기: {}", file.relative)
                    })));
                    fit.limit(&button, side, true);
                    let mut detail = String::new();
                    if !dir.is_empty() {
                        detail.push_str(&dir);
                        detail.push_str(" · ");
                    }
                    if file.unreadable {
                        detail.push_str("댓글 파일을 읽지 못함");
                    } else {
                        detail.push_str(&format!("댓글 {}", file.comments));
                        if file.missing > 0 {
                            detail.push_str(&format!(" · 대상 없음 {}", file.missing));
                        }
                    }
                    let detail_line = fit.line(
                        &detail,
                        side + 16.0,
                        NSLineBreakMode::ByTruncatingHead,
                        true,
                        mtm,
                    );
                    caption(&detail_line);
                    if file.missing > 0 || file.unreadable {
                        detail_line.setTextColor(Some(&NSColor::systemRedColor()));
                    }
                    let entry = stack(mtm, true, 0.0);
                    entry.addArrangedSubview(&button);
                    entry.addArrangedSubview(&detail_line);
                    entry.setEdgeInsets(NSEdgeInsets {
                        top: 0.0,
                        left: 0.0,
                        bottom: 0.0,
                        right: 0.0,
                    });
                    detail_line
                        .leadingAnchor()
                        .constraintEqualToAnchor_constant(&entry.leadingAnchor(), 8.0)
                        .setActive(true);
                    r.list.addArrangedSubview(&entry);
                }
            }
        }
        *self.files.borrow_mut() = files;
    }
}

impl SurfaceView for HtmlReviewSurface {
    fn ns_view(&self) -> Retained<NSView> {
        Retained::into_super(Retained::into_super(self.root.clone()))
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
        self.token.set(token);
        if token != self.loaded_token {
            match &s.document {
                Some(d) => self.load_document(d, s),
                None => self.unload(),
            }
            self.loaded_token = token;
            self.selected = None;
            // 새 페이지는 초기값(핀 표시·DOM 트리)을 주입 스크립트로 받고, 이전 문서의 요청은 실행하지 않는다.
            self.applied_markers_visible = s.markers_visible;
            self.applied_request = s.page_request.map(|r| r.seq);
            self.applied_dom_tree = s.show_dom_tree;
            self.applied_records_sync = s.records_sync;
            self.dom.reset(token);
        }
        if s.markers_visible != self.applied_markers_visible {
            eval(&self.web, &markers_visible_script(s.markers_visible));
            self.applied_markers_visible = s.markers_visible;
        }
        if let Some(r) = s.page_request {
            if self.applied_request != Some(r.seq) {
                eval(&self.web, page_request_script(r.kind));
                self.applied_request = Some(r.seq);
            }
        }
        if s.show_dom_tree != self.applied_dom_tree {
            eval(
                &self.web,
                &bridge_call("setDomTree", &serde_json::json!(s.show_dom_tree)),
            );
            self.applied_dom_tree = s.show_dom_tree;
        }
        self.panes.show_tree(&self.dom.section, s.show_dom_tree);
        if let Some(layout) = s.layout {
            self.panes.restore(layout);
        }
        if s.records_sync != self.applied_records_sync {
            // 사이드바에서 해결·삭제한 댓글을 페이지 저장소에 다시 넣는다.
            if let Some(d) = &s.document {
                let records = serde_json::to_value(&d.records).unwrap_or_default();
                eval(&self.web, &bridge_call("setRecords", &records));
            }
            self.applied_records_sync = s.records_sync;
        }
        if s.selected != self.selected {
            if let Some(id) = &s.selected {
                eval(&self.web, &bridge_call("select", &serde_json::json!(id)));
            }
            self.selected = s.selected.clone();
        }
        self.render_controls(s);
        self.render_header(s);
        self.render_list(s);
        self.render_files(s);
        Ok(())
    }
}

impl Drop for HtmlReviewSurface {
    fn drop(&mut self) {
        // 송신기 해제: 교체된 뷰의 페이지 메시지가 더는 들어오지 않게 한다.
        unsafe {
            self.content
                .removeScriptMessageHandlerForName(&ns(MESSAGE_HANDLER_NAME));
            self.content.removeAllUserScripts();
        }
    }
}
