//! 3단 배치의 너비 조절: 분할선 끌기, 분할선 두 번 클릭으로 기본 너비, 사이드바 접기·펼치기,
//! 댓글 목록과 DOM 트리 사이의 위아래 비율.
//!
//! 너비·접힘·비율은 [`PaneLayout`] 하나로 다룬다. 사용자가 바꾸면(끌기를 마칠 때, 두 번 클릭, 접기
//! 버튼) `set-layout` 명령으로 모듈에 보내고, 모듈은 작업 기록(`workspace.json`)에 남긴다. 모듈이 준
//! 값이 지금 화면과 다를 때만(다음 활성화의 복원) 화면에 적용한다.
//!
//! 사이드바 안의 글자 폭은 사이드바 너비를 따라간다([`Fit`]). 같은 폭 제약은 사이드바에 대한 상대
//! 제약으로 걸고, 줄바꿈 폭(`preferredMaxLayoutWidth`)과 말줄임 상한처럼 상수로만 줄 수 있는 값은
//! 분할 뷰가 배치를 마칠 때마다 고친다. 상수 폭이 끌기를 막지 않도록 모두 "이하" 이거나 압축 저항이 낮다.

use crate::view_api::CommandSender;
use html_review::{set_layout_command, PaneLayout};
use objc2::{define_class, msg_send, rc::Retained, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSLayoutConstraint, NSLayoutConstraintOrientation, NSLineBreakMode, NSResponder, NSScrollView,
    NSSplitView, NSTextField, NSView,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSString};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

type Hook = Box<dyn Fn()>;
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
    /// 분할선 끌기를 마쳤다(마우스를 뗐다).
    drag_end: RefCell<Option<Hook>>,
    /// 분할선을 두 번 클릭했다(분할 뷰 좌표).
    double_click: RefCell<Option<PointHook>>,
    /// 배치를 마쳤다(창 크기 변경·끌기 중 포함).
    laid_out: RefCell<Option<Hook>>,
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
            // 상위 구현이 마우스를 뗄 때까지 끌기를 추적하고 돌아온다.
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            if let Some(f) = &*self.ivars().drag_end.borrow() {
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
);

impl ResizableSplit {
    pub(crate) fn new(mtm: MainThreadMarker, frame: NSRect, vertical: bool) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SplitIvars::default());
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setVertical(vertical);
        this.setDividerStyle(objc2_app_kit::NSSplitViewDividerStyle::Thin);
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
    left_min: Retained<NSLayoutConstraint>,
    right_min: Retained<NSLayoutConstraint>,
    left_button: Retained<NSButton>,
    right_button: Retained<NSButton>,
    pub(crate) left_fit: Rc<Fit>,
    pub(crate) right_fit: Rc<Fit>,
    current: Cell<PaneLayout>,
    tree_shown: Cell<bool>,
    /// 창에 붙은 뒤 실제 크기로 한 번 다시 놓았다. 그 전의 창 크기 변경은 분할 뷰가 비례로 나눠
    /// 사이드바 너비가 달라진다.
    settled: Cell<bool>,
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
        let width = |v: &NSView, min: f64, max: f64| {
            let lo = v.widthAnchor().constraintGreaterThanOrEqualToConstant(min);
            lo.setActive(true);
            v.widthAnchor()
                .constraintLessThanOrEqualToConstant(max)
                .setActive(true);
            lo
        };
        let left_min = width(&parts.left, PaneLayout::LEFT_MIN, PaneLayout::LEFT_MAX);
        let right_min = width(&parts.right, PaneLayout::RIGHT_MIN, PaneLayout::RIGHT_MAX);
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
            left_min,
            right_min,
            left_button: parts.left_button,
            right_button: parts.right_button,
            left_fit: parts.left_fit,
            right_fit: parts.right_fit,
            current: Cell::new(PaneLayout::default()),
            tree_shown: Cell::new(false),
            settled: Cell::new(false),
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
        *r.drag_end.borrow_mut() = Some(hook(Self::root_dragged));
        *r.double_click.borrow_mut() = Some(point_hook(Self::root_double_clicked));
        *r.laid_out.borrow_mut() = Some(hook(Self::laid_out));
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

    /// 배치를 화면에 적용한다.
    fn place(&self, l: PaneLayout) {
        self.left_min.setActive(!l.left_collapsed);
        self.right_min.setActive(!l.right_collapsed);
        self.left.setHidden(l.left_collapsed);
        self.right.setHidden(l.right_collapsed);
        self.root.adjustSubviews();
        let total = self.root.frame().size.width;
        if !l.left_collapsed {
            self.root.setPosition_ofDividerAtIndex(l.left_width, 0);
        }
        if !l.right_collapsed {
            let d = self.root.dividerThickness();
            self.root
                .setPosition_ofDividerAtIndex(total - l.right_width - d, 1);
        }
        self.left_fit.set_width(l.left_width);
        self.right_fit.set_width(l.right_width);
        self.place_tree();
        for (button, collapsed, what) in [
            (&self.left_button, l.left_collapsed, "파일 목록"),
            (&self.right_button, l.right_collapsed, "댓글"),
        ] {
            button.setState(if collapsed {
                NSControlStateValueOff
            } else {
                NSControlStateValueOn
            });
            let tip = if collapsed {
                format!("{what} 사이드바 펼치기")
            } else {
                format!("{what} 사이드바 접기")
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

    fn laid_out(&self) {
        if !self.settled.get() && self.root.window().is_some() && self.root.frame().size.width > 0.0
        {
            self.settled.set(true);
            self.place(self.current.get());
        }
        self.sync_fits();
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

    fn root_dragged(&self) {
        let (left, right) = self.widths();
        let mut l = self.current.get();
        if !l.left_collapsed && left >= 1.0 {
            l.left_width = left.round();
        }
        if !l.right_collapsed && right >= 1.0 {
            l.right_width = right.round();
        }
        self.commit(l);
    }

    /// 두 번 클릭한 분할선 쪽 사이드바를 기본 너비로 되돌린다.
    fn root_double_clicked(&self, p: NSPoint) {
        let left_edge = self.left.frame().size.width;
        let right_edge = self.root.frame().size.width - self.right.frame().size.width;
        let mut l = self.current.get();
        let near_left = !l.left_collapsed
            && (l.right_collapsed || (p.x - left_edge).abs() <= (p.x - right_edge).abs());
        if near_left {
            l.left_width = PaneLayout::LEFT_DEFAULT;
        } else if !l.right_collapsed {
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

    /// 접기 버튼. 접힌 사이드바는 같은 버튼으로 다시 편다.
    pub(crate) fn toggle(&self, left: bool) {
        let mut l = self.current.get();
        if left {
            l.left_collapsed = !l.left_collapsed;
        } else {
            l.right_collapsed = !l.right_collapsed;
        }
        self.place(l);
        self.commit(l);
    }
}
