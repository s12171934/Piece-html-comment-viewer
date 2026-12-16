//! 3단 배치의 너비 조절: 분할선 끌기, 분할선 두 번 클릭으로 기본 너비, 사이드바 접기·펼치기,
//! 댓글 목록과 DOM 트리 사이의 위아래 비율.
//!
//! 너비·접힘·비율은 [`PaneLayout`] 하나로 다룬다. 사용자가 바꾸면(분할선을 실제로 옮긴 끌기, 두 번
//! 클릭, 접기 버튼) `set-layout` 명령으로 모듈에 보내고, 모듈은 작업 기록(`workspace.json`)에 남긴다.
//! 모듈이 준 값이 지금 화면과 다를 때만(다음 활성화의 복원) 화면에 적용한다.
//!
//! 호스트가 주는 폭은 정해져 있지 않다(보드는 피스 뷰를 프레임으로 붙인다). 그래서 필수(required)
//! 최소 폭은 웹뷰 칸 하나뿐이고, 화면 너비는 폭이 바뀔 때마다 [`PaneLayout::fit`] 으로 기록된 너비에서
//! 계산한다: 모자라면 사이드바를 줄이고, 그래도 모자라면 파일 → 댓글 순으로 잠시 접는다. 이렇게 줄거나
//! 접힌 상태는 기록하지 않는다.
//!
//! 사이드바 안의 글자 폭은 사이드바 너비를 따라간다([`Fit`]). 같은 폭 제약은 사이드바에 대한 상대
//! 제약으로 걸고, 줄바꿈 폭(`preferredMaxLayoutWidth`)과 말줄임 상한처럼 상수로만 줄 수 있는 값은
//! 분할 뷰가 배치를 마칠 때마다 고친다. 상수 폭이 끌기를 막지 않도록 모두 "이하" 이거나 압축 저항이 낮다.

use crate::view_api::CommandSender;
use html_review::{set_layout_command, PaneFit, PaneLayout};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSLayoutConstraint, NSLayoutConstraintOrientation, NSLineBreakMode, NSResponder, NSScrollView,
    NSSplitView, NSSplitViewDelegate, NSTextField, NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSString};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

type Hook = Box<dyn Fn()>;

type LimitHook = Box<dyn Fn(isize, f64, bool) -> f64>;
type PointHook = Box<dyn Fn(NSPoint)>;

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// 사이드바 너비를 따라가는 폭 하나.
enum FitTarget {
    /// 줄바꿈 글: `preferredMaxLayoutWidth`.
    Wrap(Retained<NSTextField>),
    /// "이하" 폭 제약의 상수.
    Limit(Retained<NSLayoutConstraint>),
}

struct FitItem {
    target: FitTarget,
    /// 사이드바 너비에서 뺄 값(여백·버튼 칸).
    offset: f64,
    /// 목록 행처럼 다시 그릴 때 버리는 항목.
    transient: bool,
}

/// 한 사이드바의 너비와, 그 너비를 따라가는 글자 폭들.
pub(crate) struct Fit {
    width: Cell<f64>,
    items: RefCell<Vec<FitItem>>,
}

impl Fit {
    pub(crate) fn new(width: f64) -> Rc<Self> {
        Rc::new(Self {
            width: Cell::new(width),
            items: RefCell::new(Vec::new()),
        })
    }

    fn avail(&self, offset: f64) -> f64 {
        (self.width.get() - offset).max(40.0)
    }

    fn apply(&self, item: &FitItem) {
        let w = self.avail(item.offset);
        match &item.target {
            FitTarget::Wrap(l) => {
                if l.preferredMaxLayoutWidth() != w {
                    l.setPreferredMaxLayoutWidth(w);
                    // 줄 수가 바뀌면 높이도 바뀐다. 목록처럼 스크롤 안에 있는 글은 알려야 다시 잰다.
                    l.invalidateIntrinsicContentSize();
                }
            }
            FitTarget::Limit(c) => {
                if c.constant() != w {
                    c.setConstant(w);
                }
            }
        }
    }

    fn push(&self, target: FitTarget, offset: f64, transient: bool) {
        let item = FitItem {
            target,
            offset,
            transient,
        };
        self.apply(&item);
        self.items.borrow_mut().push(item);
    }

    /// 사이드바 너비가 바뀌었다. 같은 값이면 아무것도 하지 않는다(배치 반복을 막는다).
    pub(crate) fn set_width(&self, width: f64) {
        if width < 1.0 || (self.width.get() - width).abs() < 0.5 {
            return;
        }
        self.width.set(width);
        for item in self.items.borrow().iter() {
            self.apply(item);
        }
    }

    /// 다시 그리는 목록의 항목을 버린다.
    pub(crate) fn clear_transient(&self) {
        self.items.borrow_mut().retain(|i| !i.transient);
    }

    /// 여러 줄 설명(줄바꿈). 줄바꿈 폭은 사이드바 너비 − `offset`.
    pub(crate) fn wrapping(
        &self,
        text: &str,
        offset: f64,
        transient: bool,
        mtm: MainThreadMarker,
    ) -> Retained<NSTextField> {
        let l = NSTextField::wrappingLabelWithString(&ns(text), mtm);
        self.wrap_label(&l, offset, transient);
        l
    }

    /// 이미 만든 줄바꿈 글의 줄바꿈 폭을 사이드바 너비 − `offset` 으로 둔다.
    pub(crate) fn wrap_label(&self, l: &Retained<NSTextField>, offset: f64, transient: bool) {
        // 사이드바를 좁힐 때 이전 줄바꿈 폭이 끌기를 막지 않게 한다.
        l.setContentCompressionResistancePriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        // 줄이 늘면 높이도 늘어야 한다(세로로는 눌리지 않게).
        l.setContentCompressionResistancePriority_forOrientation(
            1000.0,
            NSLayoutConstraintOrientation::Vertical,
        );
        self.push(FitTarget::Wrap(l.clone()), offset, transient);
    }

    /// 한 줄 글자. 넘치면 `mode` 로 말줄임한다. 폭 상한은 사이드바 너비 − `offset`.
    pub(crate) fn line(
        &self,
        text: &str,
        offset: f64,
        mode: NSLineBreakMode,
        transient: bool,
        mtm: MainThreadMarker,
    ) -> Retained<NSTextField> {
        let l = NSTextField::labelWithString(&ns(text), mtm);
        l.setLineBreakMode(mode);
        self.limit(&l, offset, transient);
        l
    }

    /// `view` 의 폭 상한을 사이드바 너비 − `offset` 으로 둔다(압축 저항을 낮춰 말줄임되게 한다).
    pub(crate) fn limit(&self, view: &NSView, offset: f64, transient: bool) {
        view.setContentCompressionResistancePriority_forOrientation(
            1.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        let c = view
            .widthAnchor()
            .constraintLessThanOrEqualToConstant(self.avail(offset));
        c.setActive(true);
        self.push(FitTarget::Limit(c), offset, transient);
    }
}

/// `view` 의 폭을 `container` 폭 − `inset` 으로 맞춘다(둘이 같은 계층에 있어야 한다).
pub(crate) fn match_width(view: &NSView, container: &NSView, inset: f64) {
    view.widthAnchor()
        .constraintEqualToAnchor_constant(&container.widthAnchor(), -inset)
        .setActive(true);
}

#[derive(Default)]
pub struct SplitIvars {
    /// 분할선 끌기를 시작했다(마우스를 눌렀다).
    drag_start: RefCell<Option<Hook>>,
    /// 분할선 끌기를 마쳤다(마우스를 뗐다).
    drag_end: RefCell<Option<Hook>>,
    /// 분할선을 두 번 클릭했다(분할 뷰 좌표).
    double_click: RefCell<Option<PointHook>>,
    /// 배치를 마쳤다(창 크기 변경·끌기 중 포함).
    laid_out: RefCell<Option<Hook>>,
    /// 끄는 분할선의 허용 범위(분할선 번호, 제안 위치, 최대 쪽인가). 없으면 제안 그대로.
    limit: RefCell<Option<LimitHook>>,
    /// 배치가 끝난 다음 차례에 할 일([`ResizableSplit::later`]).
    later: RefCell<Option<Hook>>,
}

define_class!(
    // SAFETY: NSSplitView 하위 클래스. 분할선 마우스 처리와 배치 뒤에 콜백을 부를 뿐, 나머지는
    // 상위 구현에 맡긴다. 분할 뷰의 mouseDown: 은 분할선을 누를 때만 온다.
    #[unsafe(super(NSSplitView, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewResizableSplit"]
    #[ivars = SplitIvars]
    pub struct ResizableSplit;

    impl ResizableSplit {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if event.clickCount() == 2 {
                let p = self.convertPoint_fromView(event.locationInWindow(), None);
                if let Some(f) = &*self.ivars().double_click.borrow() {
                    f(p);
                }
                return;
            }
            if let Some(f) = &*self.ivars().drag_start.borrow() {
                f();
            }
            // 상위 구현이 마우스를 뗄 때까지 끌기를 추적하고 돌아온다.
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            if let Some(f) = &*self.ivars().drag_end.borrow() {
                f();
            }
        }

        #[unsafe(method(htmlReviewLater:))]
        fn run_later(&self, _arg: Option<&AnyObject>) {
            if let Some(f) = &*self.ivars().later.borrow() {
                f();
            }
        }

        #[unsafe(method(layout))]
        fn layout(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            if let Some(f) = &*self.ivars().laid_out.borrow() {
                f();
            }
        }
    }

    unsafe impl NSObjectProtocol for ResizableSplit {}

    // 사이드바 최소·최대 너비는 제약이 아니라 끌기 범위로 지킨다. 제약으로 두면 호스트가 재는
    // 최소 크기(fittingSize)에 들어가 좁은 호스트를 막는다.
    unsafe impl NSSplitViewDelegate for ResizableSplit {
        #[unsafe(method(splitView:constrainMinCoordinate:ofSubviewAt:))]
        fn constrain_min(&self, _split: &NSSplitView, proposed: f64, index: isize) -> f64 {
            match &*self.ivars().limit.borrow() {
                Some(f) => f(index, proposed, false),
                None => proposed,
            }
        }

        #[unsafe(method(splitView:constrainMaxCoordinate:ofSubviewAt:))]
        fn constrain_max(&self, _split: &NSSplitView, proposed: f64, index: isize) -> f64 {
            match &*self.ivars().limit.borrow() {
                Some(f) => f(index, proposed, true),
                None => proposed,
            }
        }
    }
);

impl ResizableSplit {
    /// `later` 훅을 지금 배치가 끝난 다음 차례(런 루프)에 부른다.
    fn later(&self) {
        let none: Option<&AnyObject> = None;
        let _: () = unsafe {
            msg_send![self, performSelector: sel!(htmlReviewLater:), withObject: none, afterDelay: 0.0f64]
        };
    }

    pub(crate) fn new(mtm: MainThreadMarker, frame: NSRect, vertical: bool) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SplitIvars::default());
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setVertical(vertical);
        this.setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
        this.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this
    }
}

/// 3단 배치의 상태와 조작. 분할 뷰 콜백·접기 버튼이 약한 참조로 부른다.
pub(crate) struct PaneControl {
    root: Retained<ResizableSplit>,
    inner: Retained<ResizableSplit>,
    left: Retained<NSView>,
    right: Retained<NSView>,
    /// 우측 위아래 분할의 위 칸(댓글 목록).
    list: Retained<NSScrollView>,
    left_button: Retained<NSButton>,
    right_button: Retained<NSButton>,
    pub(crate) left_fit: Rc<Fit>,
    pub(crate) right_fit: Rc<Fit>,
    /// 기록된 배치(사용자가 정한 값). 화면 너비는 여기서 폭에 맞춰 계산한다.
    current: Cell<PaneLayout>,
    /// 지금 화면에 놓은 너비(숨긴 쪽은 `None`).
    shown: Cell<PaneFit>,
    /// 이 폭에서 사용자가 직접 편 쪽(자동으로 접지 않음). 폭이 바뀌면 지운다.
    keep: Cell<(bool, bool)>,
    /// 마지막으로 배치한 분할 뷰 폭. 폭이 바뀔 때만 다시 계산한다(끌기 중에는 그대로).
    placed_width: Cell<f64>,
    /// 끌기를 시작할 때의 사이드바 너비.
    drag_from: Cell<(f64, f64)>,
    /// 폭이 바뀌어 다시 놓기를 다음 차례로 미뤄 두었다.
    replace_pending: Cell<bool>,
    /// 창에 붙은 뒤 한 번 놓았다.
    placed_window: Cell<bool>,
    tree_shown: Cell<bool>,
    sender: CommandSender,
}

pub(crate) struct PaneParts {
    pub root: Retained<ResizableSplit>,
    pub inner: Retained<ResizableSplit>,
    pub left: Retained<NSView>,
    pub right: Retained<NSView>,
    pub list: Retained<NSScrollView>,
    pub left_button: Retained<NSButton>,
    pub right_button: Retained<NSButton>,
    pub left_fit: Rc<Fit>,
    pub right_fit: Rc<Fit>,
}

impl PaneControl {
    pub(crate) fn new(parts: PaneParts, sender: CommandSender) -> Rc<Self> {
        // 호스트가 재는 최소 크기(fittingSize)는 이 두 필수 제약뿐이다: 폭은 웹뷰 최소(사이드바는
        // 모자라면 줄거나 접힌다), 높이는 사이드바 머리 부분이 들어가는 정도. 분할 뷰는 칸의 제약을
        // 자기 최소 크기로 올려 주지 않으므로 직접 건다.
        parts
            .root
            .widthAnchor()
            .constraintGreaterThanOrEqualToConstant(PaneLayout::WEB_MIN)
            .setActive(true);
        parts
            .root
            .heightAnchor()
            .constraintGreaterThanOrEqualToConstant(PaneLayout::SURFACE_MIN_HEIGHT)
            .setActive(true);
        // 최대 너비만 제약으로 둔다(최소 크기에 들어가지 않는다). 최소 너비는 끌기 범위로 지킨다.
        for (v, max) in [
            (&parts.left, PaneLayout::LEFT_MAX),
            (&parts.right, PaneLayout::RIGHT_MAX),
        ] {
            v.widthAnchor()
                .constraintLessThanOrEqualToConstant(max)
                .setActive(true);
        }
        // 창 크기가 바뀌면 가운데 웹뷰가 늘고 준다(가장 낮은 쪽이 먼저 바뀐다). 사이드바 값은 분할선
        // 위치 지정(`setPosition`)보다 낮아야 처음 너비·복원·기본 너비 되돌리기가 먹는다.
        parts.root.setHoldingPriority_forSubviewAtIndex(260.0, 0);
        parts.root.setHoldingPriority_forSubviewAtIndex(250.0, 1);
        parts.root.setHoldingPriority_forSubviewAtIndex(260.0, 2);
        parts.inner.setHoldingPriority_forSubviewAtIndex(240.0, 0);
        parts.inner.setHoldingPriority_forSubviewAtIndex(260.0, 1);

        let this = Rc::new(Self {
            root: parts.root,
            inner: parts.inner,
            left: parts.left,
            right: parts.right,
            list: parts.list,
            left_button: parts.left_button,
            right_button: parts.right_button,
            left_fit: parts.left_fit,
            right_fit: parts.right_fit,
            current: Cell::new(PaneLayout::default()),
            shown: Cell::new(PaneFit {
                left: Some(PaneLayout::LEFT_DEFAULT),
                right: Some(PaneLayout::RIGHT_DEFAULT),
            }),
            keep: Cell::new((false, false)),
            placed_width: Cell::new(0.0),
            drag_from: Cell::new((0.0, 0.0)),
            replace_pending: Cell::new(false),
            placed_window: Cell::new(false),
            tree_shown: Cell::new(false),
            sender,
        });
        let weak = Rc::downgrade(&this);
        let hook = |f: fn(&Self)| -> Hook {
            let w: Weak<Self> = weak.clone();
            Box::new(move || {
                if let Some(c) = w.upgrade() {
                    f(&c)
                }
            })
        };
        let point_hook = |f: fn(&Self, NSPoint)| -> PointHook {
            let w: Weak<Self> = weak.clone();
            Box::new(move |p| {
                if let Some(c) = w.upgrade() {
                    f(&c, p)
                }
            })
        };
        let r = this.root.ivars();
        *r.drag_start.borrow_mut() = Some(hook(Self::root_drag_started));
        *r.drag_end.borrow_mut() = Some(hook(Self::root_dragged));
        *r.double_click.borrow_mut() = Some(point_hook(Self::root_double_clicked));
        *r.laid_out.borrow_mut() = Some(hook(Self::laid_out));
        *r.later.borrow_mut() = Some(hook(Self::replace_now));
        let w = weak.clone();
        *r.limit.borrow_mut() = Some(Box::new(move |index, proposed, max| {
            w.upgrade()
                .map_or(proposed, |c| c.divider_limit(index, proposed, max))
        }));
        let i = this.inner.ivars();
        *i.drag_end.borrow_mut() = Some(hook(Self::inner_dragged));
        *i.double_click.borrow_mut() = Some(point_hook(Self::inner_double_clicked));
        this.place(this.current.get());
        this
    }

    /// 모듈이 준 배치. 지금 화면과 같으면(방금 보낸 값의 되돌림 포함) 그대로 둔다.
    pub(crate) fn restore(&self, layout: PaneLayout) {
        let layout = layout.clamped();
        if layout != self.current.get() {
            self.current.set(layout);
            self.place(layout);
        }
    }

    /// 기록된 배치 `l` 을 지금 폭에 맞춰 화면에 놓는다.
    fn place(&self, l: PaneLayout) {
        let total = self.root.frame().size.width;
        let d = self.root.dividerThickness();
        let (keep_left, keep_right) = self.keep.get();
        let fit = if total > 0.0 {
            l.fit(total, d, keep_left, keep_right)
        } else {
            l.fit(f64::INFINITY, d, false, false)
        };
        self.placed_width.set(total);
        self.shown.set(fit);
        self.left.setHidden(fit.left.is_none());
        self.right.setHidden(fit.right.is_none());
        self.root.adjustSubviews();
        if let Some(w) = fit.left {
            self.root.setPosition_ofDividerAtIndex(w, 0);
            self.left_fit.set_width(w);
        }
        if let Some(w) = fit.right {
            self.root.setPosition_ofDividerAtIndex(total - w - d, 1);
            self.right_fit.set_width(w);
        }
        self.place_tree();
        for (button, shown, what) in [
            (&self.left_button, fit.left.is_some(), "파일 목록"),
            (&self.right_button, fit.right.is_some(), "댓글"),
        ] {
            button.setState(if shown {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            let tip = if shown {
                format!("{what} 사이드바 접기")
            } else {
                format!("{what} 사이드바 펼치기")
            };
            button.setToolTip(Some(&ns(&tip)));
            button.setAccessibilityLabel(Some(&ns(&tip)));
        }
    }

    fn place_tree(&self) {
        if !self.tree_shown.get() {
            return;
        }
        let height = self.inner.frame().size.height;
        if height > 0.0 {
            let pos = (height * self.current.get().list_fraction).round();
            self.inner.setPosition_ofDividerAtIndex(pos, 0);
        }
    }

    /// DOM 트리 칸을 보이거나 숨긴다. 보일 때 기록된 비율로 나눈다.
    pub(crate) fn show_tree(&self, section: &NSView, shown: bool) {
        if self.tree_shown.get() == shown {
            return;
        }
        self.tree_shown.set(shown);
        section.setHidden(!shown);
        self.inner.adjustSubviews();
        self.place_tree();
    }

    /// 바뀐 배치를 기록하라고 모듈에 보낸다.
    fn commit(&self, layout: PaneLayout) {
        let layout = layout.clamped();
        if layout == self.current.get() {
            return;
        }
        self.current.set(layout);
        (self.sender)(set_layout_command(&layout));
    }

    fn widths(&self) -> (f64, f64) {
        (self.left.frame().size.width, self.right.frame().size.width)
    }

    /// 분할 뷰가 배치를 마쳤다. 폭이 바뀌었으면(창에 처음 붙음, 창·호스트 크기 변경) 기록된 배치를
    /// 새 폭에 맞춰 다시 놓는다. 이때 생긴 너비는 기록하지 않는다. 배치 도중에 분할선을 옮기면 옛
    /// 분할선 자리가 화면에 남으므로 배치가 끝난 다음 차례에 놓는다.
    fn laid_out(&self) {
        let total = self.root.frame().size.width;
        if self.root.window().is_some()
            && total > 0.0
            && (total - self.placed_width.get()).abs() >= 0.5
            && !self.replace_pending.get()
        {
            if self.placed_window.get() {
                self.replace_pending.set(true);
                self.root.later();
            } else {
                // 창에 처음 붙었다: 그리기 전에 바로 놓는다(중간 너비로 한 번 그려지지 않게).
                self.placed_window.set(true);
                self.keep.set((false, false));
                self.place(self.current.get());
                // 분할 뷰가 방금 옮긴 칸의 프레임은 다음 배치에서야 맞는다. 글자 폭은 place 가 맞췄다.
                return;
            }
        }
        self.sync_fits();
    }

    fn replace_now(&self) {
        self.replace_pending.set(false);
        let total = self.root.frame().size.width;
        if total > 0.0 && (total - self.placed_width.get()).abs() >= 0.5 {
            // 사용자가 직접 편 쪽은 그 폭에서만 지킨다.
            self.keep.set((false, false));
            self.place(self.current.get());
        }
    }

    /// 배치가 끝날 때마다 글자 폭을 사이드바 너비에 맞춘다.
    fn sync_fits(&self) {
        let (left, right) = self.widths();
        if !self.left.isHidden() {
            self.left_fit.set_width(left);
        }
        if !self.right.isHidden() {
            self.right_fit.set_width(right);
        }
    }

    /// 끄는 분할선의 허용 범위: 사이드바는 최소~최대 너비, 웹뷰는 [`PaneLayout::WEB_MIN`] 이상.
    /// 폭이 모자라 둘을 다 지킬 수 없으면 사이드바 최소 너비를 지킨다.
    fn divider_limit(&self, index: isize, proposed: f64, max: bool) -> f64 {
        let total = self.root.frame().size.width;
        let d = self.root.dividerThickness();
        let fit = self.shown.get();
        let (lo, hi) = if index == 0 {
            let right = fit.right.map_or(0.0, |w| w + d);
            let hi = (total - right - d - PaneLayout::WEB_MIN).min(PaneLayout::LEFT_MAX);
            (PaneLayout::LEFT_MIN, hi.max(PaneLayout::LEFT_MIN))
        } else {
            let left = fit.left.map_or(0.0, |w| w + d);
            let lo = (left + PaneLayout::WEB_MIN).max(total - d - PaneLayout::RIGHT_MAX);
            let hi = total - d - PaneLayout::RIGHT_MIN;
            (lo.min(hi), hi)
        };
        if max {
            proposed.min(hi)
        } else {
            proposed.max(lo)
        }
    }

    fn root_drag_started(&self) {
        self.drag_from.set(self.widths());
    }

    /// 끌기를 마쳤다. 실제로 옮긴 사이드바의 너비만 기록한다(누르기만 했거나, 다른 쪽이 분할 뷰
    /// 사정으로 함께 바뀐 것은 기록하지 않는다).
    fn root_dragged(&self) {
        let (left, right) = self.widths();
        let (left0, right0) = self.drag_from.get();
        let fit = self.shown.get();
        let mut l = self.current.get();
        let moved_left = fit.left.is_some() && (left - left0).abs() >= 1.0;
        let moved_right = fit.right.is_some() && (right - right0).abs() >= 1.0;
        // 두 쪽이 함께 바뀌었으면 웹뷰 쪽 경계가 아니라 더 많이 움직인 쪽을 사용자가 끈 것으로 본다.
        if moved_left && (!moved_right || (left - left0).abs() >= (right - right0).abs()) {
            l.left_width = left.round();
        } else if moved_right {
            l.right_width = right.round();
        } else {
            return;
        }
        let l = l.clamped();
        self.shown.set(PaneFit {
            left: fit.left.map(|_| left.round()),
            right: fit.right.map(|_| right.round()),
        });
        self.commit(l);
    }

    /// 두 번 클릭한 분할선 쪽 사이드바를 기본 너비로 되돌린다.
    fn root_double_clicked(&self, p: NSPoint) {
        let left_edge = self.left.frame().size.width;
        let right_edge = self.root.frame().size.width - self.right.frame().size.width;
        let fit = self.shown.get();
        let mut l = self.current.get();
        let near_left = fit.left.is_some()
            && (fit.right.is_none() || (p.x - left_edge).abs() <= (p.x - right_edge).abs());
        if near_left {
            l.left_width = PaneLayout::LEFT_DEFAULT;
        } else if fit.right.is_some() {
            l.right_width = PaneLayout::RIGHT_DEFAULT;
        } else {
            return;
        }
        self.place(l);
        self.commit(l);
    }

    fn inner_dragged(&self) {
        if !self.tree_shown.get() {
            return;
        }
        let height = self.inner.frame().size.height;
        if height <= 0.0 {
            return;
        }
        let mut l = self.current.get();
        l.list_fraction = (self.list.frame().size.height / height * 1000.0).round() / 1000.0;
        self.commit(l);
    }

    fn inner_double_clicked(&self, _p: NSPoint) {
        let mut l = self.current.get();
        l.list_fraction = PaneLayout::LIST_DEFAULT;
        self.commit(l);
        self.place_tree();
    }

    /// 접기 버튼. 보이는 사이드바는 접고(기록), 숨은 사이드바는 편다. 공간이 모자라 잠시 접힌 쪽을
    /// 펴면 이 폭에서는 다시 접지 않는다(웹뷰가 좁아진다).
    pub(crate) fn toggle(&self, left: bool) {
        let fit = self.shown.get();
        let shown = if left {
            fit.left.is_some()
        } else {
            fit.right.is_some()
        };
        let mut l = self.current.get();
        let (mut keep_left, mut keep_right) = self.keep.get();
        if left {
            l.left_collapsed = shown;
            keep_left = !shown;
        } else {
            l.right_collapsed = shown;
            keep_right = !shown;
        }
        self.keep.set((keep_left, keep_right));
        self.place(l);
        self.commit(l);
    }
}
