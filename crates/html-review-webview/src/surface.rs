//! `main` 표면의 AppKit 뷰: 왼쪽 WKWebView, 오른쪽 사이드바.
//!
//! 사이드바 = 핀 조작 버튼(새 댓글·핀 숨기기·DOM 트리) + 필터·검색 + 댓글 목록 + (선택) DOM 트리.
//!
//! 상태를 바꾸는 조작은 페이지를 직접 건드리지 않는다. 버튼 → 송신기 `Command` → 모듈 `handle_action` →
//! 상태(`page_request`, `markers_visible`, `filter`…)·`Invalidate` → `update` 에서 `evaluateJavaScript` 로
//! 페이지 브리지를 부른다. 주석 모드 on/off 는 페이지가 `report-annotation` 으로 보고한 값만 그린다.
//!
//! 순수 표시 조작은 뷰 안에서 끝낸다: 목록 행·DOM 트리 행 hover 의 요소 강조, DOM 트리 펼치기/접기,
//! 페이지가 보내는 DOM 트리 데이터(`dom-tree`, 저장하지 않음). 모듈 상태에 남길 것이 없어서다.

use crate::{
    bridge_call, init_script, markers_visible_script, page_request_script, parse_page_event,
    view_api::{CommandSender, ModuleViewFactory, SurfaceView},
    DomTree, Identity, PageEvent, BRIDGE_JS, MESSAGE_HANDLER_NAME, SITEPING_WIDGET_JS,
};
use html_review::{
    actions, AnchorStatus, CommentFilter, HtmlReviewViewState, MODULE_ID, SURFACE_MAIN,
};
use module_api::{Command, ModuleId, Payload, SurfaceId, SurfaceKind, ViewState};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSButton, NSButtonType, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSFont, NSLayoutAttribute, NSMenu, NSMenuItem, NSScrollView, NSSearchField,
    NSSegmentSwitchTracking, NSSegmentedControl, NSSplitView, NSStackView, NSTextField,
    NSTrackingArea, NSTrackingAreaOptions, NSUserInterfaceLayoutOrientation, NSView,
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
    path::Path,
    rc::{Rc, Weak},
};

const SIDE_WIDTH: f64 = 380.0;
/// 한 번에 그리는 DOM 트리 행 수 상한(펼친 노드 기준). 넘으면 안내 문구를 붙인다.
const MAX_TREE_ROWS: usize = 600;

type Callback = Box<dyn Fn()>;

fn eval(web: &WKWebView, js: &str) {
    unsafe { web.evaluateJavaScript_completionHandler(&NSString::from_str(js), None) };
}

// ---------------------------------------------------------------------------
// Objective-C 클래스
// ---------------------------------------------------------------------------

pub struct HandlerIvars {
    sender: CommandSender,
    dom: Rc<dyn Fn(DomTree)>,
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
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HandlerIvars { sender, dom });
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
        content.setTranslatesAutoresizingMaskIntoConstraints(false);
        this.addSubview(content);
        content
            .leadingAnchor()
            .constraintEqualToAnchor(&this.leadingAnchor())
            .setActive(true);
        content
            .trailingAnchor()
            .constraintEqualToAnchor(&this.trailingAnchor())
            .setActive(true);
        content
            .topAnchor()
            .constraintEqualToAnchor(&this.topAnchor())
            .setActive(true);
        content
            .bottomAnchor()
            .constraintEqualToAnchor(&this.bottomAnchor())
            .setActive(true);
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
    token: Rc<Cell<Option<u64>>>,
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
    }
);

impl SidebarTarget {
    fn new(
        mtm: MainThreadMarker,
        sender: CommandSender,
        rows: Rc<RefCell<Vec<RowInfo>>>,
        token: Rc<Cell<Option<u64>>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            sender,
            rows,
            token,
        });
        unsafe { msg_send![super(this), init] }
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
// 공용 위젯
// ---------------------------------------------------------------------------

fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    l.setPreferredMaxLayoutWidth(SIDE_WIDTH - 40.0);
    l
}

fn small_button(
    title: &str,
    target: &AnyObject,
    action: objc2::runtime::Sel,
    mtm: MainThreadMarker,
) -> Retained<NSButton> {
    let b = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            mtm,
        )
    };
    b.setFont(Some(&NSFont::systemFontOfSize(11.0)));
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

/// 위에서부터 쌓이는 세로 목록을 담은 스크롤 뷰.
fn scroll_list(mtm: MainThreadMarker) -> (Retained<NSScrollView>, Retained<NSStackView>) {
    let list = stack(mtm, true, 6.0);
    list.setTranslatesAutoresizingMaskIntoConstraints(false);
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
    scroll
        .widthAnchor()
        .constraintEqualToConstant(SIDE_WIDTH - 24.0)
        .setActive(true);
    (scroll, list)
}

fn clear(list: &NSStackView) {
    for v in list.arrangedSubviews().iter() {
        list.removeArrangedSubview(&v);
        v.removeFromSuperview();
    }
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
    fn new(mtm: MainThreadMarker, web: Retained<WKWebView>) -> Rc<Self> {
        let section = stack(mtm, true, 6.0);
        let title = NSTextField::labelWithString(&NSString::from_str("DOM 트리"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        let status = label("행 위에 마우스: 요소 강조 · 우클릭: 댓글 달기", mtm);
        status.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let (scroll, list) = scroll_list(mtm);
        list.setSpacing(0.0);
        scroll
            .heightAnchor()
            .constraintEqualToConstant(300.0)
            .setActive(true);
        section.addArrangedSubview(&title);
        section.addArrangedSubview(&status);
        section.addArrangedSubview(&scroll);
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
                .setStringValue(&NSString::from_str("DOM 트리를 읽는 중…"));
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

            let line = stack(mtm, false, 2.0);
            let indent = NSView::new(mtm);
            indent.setTranslatesAutoresizingMaskIntoConstraints(false);
            indent
                .widthAnchor()
                .constraintEqualToConstant(12.0 * node.depth as f64)
                .setActive(true);
            line.addArrangedSubview(&indent);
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
            line.addArrangedSubview(&disclosure);
            let text = NSTextField::labelWithString(&NSString::from_str(&node.label()), mtm);
            text.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.0, 0.0)));
            if !node.key.is_empty() {
                text.setTextColor(Some(&NSColor::systemGreenColor()));
            }
            line.addArrangedSubview(&text);

            let menu = NSMenu::new(mtm);
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str("이 요소에 댓글 달기"),
                    Some(sel!(commentOnNode:)),
                    &NSString::from_str(""),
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
                &line,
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
        self.status.setStringValue(&NSString::from_str(&status));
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
    dom_button: Retained<NSButton>,
    filter: Retained<NSSegmentedControl>,
    search: Retained<NSSearchField>,
    result: Retained<NSTextField>,
    list: Retained<NSStackView>,
    target: Retained<SidebarTarget>,
    rows: Rc<RefCell<Vec<RowInfo>>>,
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
}

fn as_view<T: AsRef<NSView>>(v: &T) -> &NSView {
    v.as_ref()
}

impl HtmlReviewSurface {
    pub fn new(mtm: MainThreadMarker, sender: CommandSender, identity: Identity) -> Self {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 820.0));

        // 웹뷰
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        let content = unsafe { config.userContentController() };
        let web = unsafe {
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config)
        };
        unsafe { web.setInspectable(true) };
        let dom = DomPanel::new(mtm, web.clone());
        let dom_sink: Rc<dyn Fn(DomTree)> = {
            let dom = Rc::downgrade(&dom);
            Rc::new(move |tree: DomTree| {
                if let Some(d) = dom.upgrade() {
                    d.receive(tree);
                }
            })
        };
        let handler = MessageHandler::new(mtm, sender.clone(), dom_sink);
        unsafe {
            content.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                &NSString::from_str(MESSAGE_HANDLER_NAME),
            )
        };

        let rows = Rc::new(RefCell::new(Vec::new()));
        let token = Rc::new(Cell::new(None));
        let target = SidebarTarget::new(mtm, sender, rows.clone(), token.clone());
        let t: &AnyObject = target.as_ref();

        // 버튼
        let annotate_button = small_button("＋ 새 댓글", t, sel!(annotateClicked:), mtm);
        // 누름 상태로 주석 모드를 보인다(상태는 update 가 모듈 값으로 덮어쓴다).
        annotate_button.setButtonType(NSButtonType::PushOnPushOff);
        let markers_button = small_button("핀 숨기기", t, sel!(markersClicked:), mtm);
        let dom_button = small_button("DOM 트리", t, sel!(domTreeClicked:), mtm);
        dom_button.setButtonType(NSButtonType::PushOnPushOff);
        let controls = stack(mtm, false, 8.0);
        controls.addArrangedSubview(&annotate_button);
        controls.addArrangedSubview(&markers_button);
        controls.addArrangedSubview(&dom_button);
        let hint = label(
            "새 댓글: 페이지에서 요소를 클릭(드래그하면 영역) · Esc 로 취소",
            mtm,
        );
        hint.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        hint.setTextColor(Some(&NSColor::secondaryLabelColor()));

        let header = label("열린 파일이 없습니다.", mtm);
        header.setFont(Some(&NSFont::systemFontOfSize(11.0)));

        // 필터·검색
        let labels = NSArray::from_retained_slice(&[
            NSString::from_str("전체"),
            NSString::from_str("대상 있음"),
            NSString::from_str("대상 없음"),
        ]);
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
        let search = NSSearchField::new(mtm);
        search.setPlaceholderString(Some(&NSString::from_str("댓글·답글·대상 검색")));
        unsafe {
            search.setTarget(Some(t));
            search.setAction(Some(sel!(searchChanged:)));
        }
        search
            .widthAnchor()
            .constraintEqualToConstant(SIDE_WIDTH - 24.0)
            .setActive(true);
        let result = label("", mtm);
        result.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        result.setTextColor(Some(&NSColor::secondaryLabelColor()));

        let (scroll, list) = scroll_list(mtm);
        list.setSpacing(10.0);
        scroll
            .heightAnchor()
            .constraintGreaterThanOrEqualToConstant(140.0)
            .setActive(true);

        let side = stack(mtm, true, 10.0);
        side.setEdgeInsets(NSEdgeInsets {
            top: 12.0,
            left: 12.0,
            bottom: 12.0,
            right: 12.0,
        });
        let title = NSTextField::labelWithString(&NSString::from_str("댓글"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        for v in [
            as_view(&title),
            as_view(&controls),
            as_view(&hint),
            as_view(&header),
            as_view(&filter),
            as_view(&search),
            as_view(&result),
            as_view(&scroll),
            as_view(&dom.section),
        ] {
            side.addArrangedSubview(v);
        }
        side.widthAnchor()
            .constraintEqualToConstant(SIDE_WIDTH)
            .setActive(true);

        let root = NSSplitView::initWithFrame(NSSplitView::alloc(mtm), frame);
        root.setVertical(true);
        root.addArrangedSubview(&web);
        root.addArrangedSubview(&side);
        root.setHoldingPriority_forSubviewAtIndex(250.0, 0);
        root.setHoldingPriority_forSubviewAtIndex(750.0, 1);

        Self {
            mtm,
            root,
            web,
            content,
            header,
            annotate_button,
            markers_button,
            dom_button,
            filter,
            search,
            result,
            list,
            target,
            rows,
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
        }
    }

    /// 문서를 웹뷰에 연다. 주입 스크립트를 이 문서의 것으로 바꾼 뒤 읽는다.
    fn load_document(&self, state: &html_review::DocumentView, s: &HtmlReviewViewState) {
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

    fn render_controls(&self, s: &HtmlReviewViewState) {
        let open = s.document.is_some();
        for b in [
            &self.annotate_button,
            &self.markers_button,
            &self.dom_button,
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
        self.dom_button.setState(if s.show_dom_tree {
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
            self.filter
                .setLabel_forSegment(&NSString::from_str(text), i as isize);
            self.filter.setWidth_forSegment(0.0, i as isize);
        }
        self.filter.setSelectedSegment(match s.filter {
            CommentFilter::All => 0,
            CommentFilter::Present => 1,
            CommentFilter::Missing => 2,
        });
        self.filter.setEnabled(open);
        self.search.setEnabled(open);
        // 검색어는 사용자가 치는 칸이 원천이다. 편집 중이 아닐 때만 모듈 값으로 맞춘다.
        let typed = self.search.stringValue().to_string();
        if typed.trim() != s.search && self.search.currentEditor().is_none() {
            self.search.setStringValue(&NSString::from_str(&s.search));
        }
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
                header.push(format!(
                    "댓글 {}개 · 대상 요소 없음 {}개",
                    s.total_count, s.missing_count
                ));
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
        let color = if s.error.is_some() {
            NSColor::systemRedColor()
        } else {
            NSColor::secondaryLabelColor()
        };
        self.header.setTextColor(Some(&color));

        let filtered = s.filter != CommentFilter::All || !s.search.is_empty();
        let result = if s.document.is_none() {
            String::new()
        } else if s.comments.is_empty() && s.total_count > 0 {
            "조건에 맞는 댓글이 없습니다.".to_string()
        } else if filtered {
            format!("{}개 표시 (전체 {}개)", s.comments.len(), s.total_count)
        } else {
            "정렬: 대상 요소의 문서 순서 · 대상 요소 없음은 아래".to_string()
        };
        self.result.setStringValue(&NSString::from_str(&result));

        clear(&self.list);
        let t: &AnyObject = self.target.as_ref();
        let mut infos = Vec::with_capacity(s.comments.len());
        for (i, row) in s.comments.iter().enumerate() {
            infos.push(RowInfo {
                id: row.id.clone(),
                status: row.status.clone(),
            });
            let selected = s.selected.as_deref() == Some(row.id.as_str());
            let mut lines = vec![format!(
                "{}{}",
                if selected { "▶ " } else { "" },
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
            let resolved = row.status == "resolved";
            lines.push(format!(
                "   {} · {} · 답글 {}",
                if resolved { "해결됨" } else { "열림" },
                row.author,
                row.reply_count
            ));
            if !status.is_empty() {
                lines.push(format!("   {status}"));
            }
            if !row.matched.is_empty() {
                lines.push(format!("   일치: {}", row.matched.join("·")));
            }
            let text = label(&lines.join("\n"), mtm);
            text.setPreferredMaxLayoutWidth(SIDE_WIDTH - 120.0);
            if row.target_missing {
                text.setTextColor(Some(&NSColor::systemRedColor()));
            } else if resolved {
                text.setTextColor(Some(&NSColor::secondaryLabelColor()));
            }
            let buttons = stack(mtm, true, 2.0);
            for (title, action) in [
                ("보기", sel!(rowClicked:)),
                (
                    if resolved { "다시 열기" } else { "해결" },
                    sel!(resolveClicked:),
                ),
                ("삭제", sel!(deleteClicked:)),
            ] {
                let b = small_button(title, t, action, mtm);
                b.setTag(i as isize);
                buttons.addArrangedSubview(&b);
            }
            let line = stack(mtm, false, 8.0);
            line.setAlignment(NSLayoutAttribute::Top);
            line.addArrangedSubview(&buttons);
            line.addArrangedSubview(&text);

            // hover: 대상 요소를 페이지에서 강조한다(대상 요소 없음은 강조하지 않음).
            let missing = row.anchor_status == AnchorStatus::Missing;
            let web_in = self.web.clone();
            let web_out = self.web.clone();
            let id = row.id.clone();
            let hover = HoverRow::new(
                mtm,
                &line,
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
            self.list.addArrangedSubview(&hover);
        }
        if s.total_count == 0 && s.document.is_some() {
            let hint = label(
                "아직 댓글이 없습니다. 위의 \"새 댓글\" 을 누르고 페이지에서 요소를 클릭하세요.",
                mtm,
            );
            self.list.addArrangedSubview(&hint);
        }
        *self.rows.borrow_mut() = infos;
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
        self.dom.section.setHidden(!s.show_dom_tree);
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
