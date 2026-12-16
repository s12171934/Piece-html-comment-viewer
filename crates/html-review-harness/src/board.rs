//! 보드(mac-module-shell 프로토타입) 대역: 창 왼쪽 열에 보드의 사이드바 항목과 **피스 설정**을 흉내 낸다.
//!
//! 보드가 하는 만큼만 한다(prototype `ShellApp.swift` 피스 설정, `ShellStore.swift`,
//! `PiecePresentation.swift`).
//! - `presentation.sidebar` 를 선언했으면 **사이드바에 표시** 스위치를 둔다. 값은 보드가 소유한다:
//!   보드는 자기 UserDefaults 에, 하네스는 `<data-dir>/board/sidebar-visibility.json` 에 둔다.
//!   기본값은 `visibleByDefault`(없으면 켜짐). 끄면 사이드바 항목만 숨긴다.
//! - `presentation.settings` 의 토글마다 스위치를 둔다. 값은 모듈 설정 범위
//!   `settings/modules/<id>/<key>` 에 `true`/`false` 로 쓴다(모듈 설정 코드와 같은 파일).
//!   보드처럼 모듈에 따로 알리지 않는다. 모듈은 다음에 설정을 읽을 때 반영한다.
//!
//! 보드에 없는 사이드바 이름·색 편집이나 텍스트·선택 설정은 두지 않는다.
//!
//! 열 머리의 버튼으로 열을 접고 편다(하네스 전용). 접힌 열은 그 버튼만 남은 좁은 띠가 되고,
//! 접힘 상태는 `<data-dir>/board/layout.json` 에 두어 다음 실행에 복원한다.

use module_api::Settings;
use module_host::{FileSettings, PieceManifest, PiecePresentation};
use objc2::{
    define_class, msg_send, rc::Retained, sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSCellImagePosition, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSImage, NSLayoutAttribute,
    NSLayoutConstraint, NSStackView, NSTextField, NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSEdgeInsets, NSObject, NSObjectProtocol, NSString};
use std::{cell::Cell, collections::BTreeMap, fs, path::PathBuf, rc::Rc};

/// 보드 대역 열 너비.
pub const BOARD_WIDTH: f64 = 230.0;
/// 접힌 보드 대역 열 너비(펼치기 버튼만 남는다).
const COLLAPSED_WIDTH: f64 = 36.0;

/// 하네스가 빌드될 때의 저장소 `piece.json`(보드는 설치 커밋의 것을 읽는다).
pub const PIECE_JSON: &str = include_str!("../../../piece.json");

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// 보드가 소유한 사이드바 표시 값(피스 id → 표시 여부).
struct Visibility {
    path: PathBuf,
}

impl Visibility {
    fn load(&self) -> BTreeMap<String, bool> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn store(&self, id: &str, visible: bool) -> Result<(), String> {
        let mut all = self.load();
        all.insert(id.to_string(), visible);
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        fs::write(&self.path, json).map_err(|e| e.to_string())
    }
}

/// 하네스가 소유한 보드 대역 열 상태(접힘).
struct ColumnLayout {
    path: PathBuf,
}

impl ColumnLayout {
    fn collapsed(&self) -> bool {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("collapsed")?.as_bool())
            .unwrap_or(false)
    }

    fn store(&self, collapsed: bool) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::json!({ "collapsed": collapsed }).to_string();
        fs::write(&self.path, json).map_err(|e| e.to_string())
    }
}

pub struct BoardIvars {
    manifest: PieceManifest,
    presentation: PiecePresentation,
    settings: Rc<FileSettings>,
    visibility: Visibility,
    item: Retained<NSButton>,
    hidden_note: Retained<NSTextField>,
    sidebar_switch: Option<Retained<NSButton>>,
    /// `presentation.settings` 순서(버튼 tag 가 위치).
    switches: Vec<Retained<NSButton>>,
    status: Retained<NSTextField>,
    column: Retained<NSStackView>,
    column_width: Retained<NSLayoutConstraint>,
    collapse_button: Retained<NSButton>,
    /// 접으면 숨기는 것: 머리 제목과 머리 아래 전부.
    body: Vec<Retained<NSView>>,
    layout: ColumnLayout,
    collapsed: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject 하위 클래스. 버튼 동작을 받아 파일에 쓸 뿐이다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewHarnessBoard"]
    #[ivars = BoardIvars]
    pub struct Board;

    unsafe impl NSObjectProtocol for Board {}

    impl Board {
        #[unsafe(method(toggleCollapsed:))]
        fn toggle_collapsed(&self, _sender: &NSButton) {
            let i = self.ivars();
            let collapsed = !i.collapsed.get();
            if let Err(e) = i.layout.store(collapsed) {
                eprintln!("[board] 접힘 상태를 저장할 수 없습니다: {e}");
            }
            eprintln!("[board] 보드 대역 접힘 = {collapsed}");
            self.set_collapsed(collapsed);
            // 펼칠 때 사이드바에서 숨긴 항목은 계속 숨긴다.
            self.refresh();
        }

        #[unsafe(method(sidebarSwitchChanged:))]
        fn sidebar_switch_changed(&self, sender: &NSButton) {
            let on = sender.state() == NSControlStateValueOn;
            let i = self.ivars();
            match i.visibility.store(&i.manifest.id, on) {
                Ok(()) => {
                    eprintln!("[board] 사이드바에 표시 = {on}");
                    self.set_status("");
                }
                Err(e) => self.set_status(&format!("사이드바 표시를 저장할 수 없습니다: {e}")),
            }
            self.refresh();
        }

        #[unsafe(method(settingSwitchChanged:))]
        fn setting_switch_changed(&self, sender: &NSButton) {
            let i = self.ivars();
            let Some(toggle) = usize::try_from(sender.tag())
                .ok()
                .and_then(|n| i.presentation.toggles().get(n))
            else {
                return;
            };
            let on = sender.state() == NSControlStateValueOn;
            match i.settings.write(&toggle.key, if on { "true" } else { "false" }) {
                Ok(()) => {
                    eprintln!("[board] 피스 설정 {} = {on}", toggle.key);
                    self.set_status("");
                }
                Err(e) => self.set_status(&format!(
                    "{}의 설정을 저장할 수 없습니다: {e}",
                    i.manifest.title
                )),
            }
        }
    }
);

impl Board {
    /// 보드 대역 열과 그 상태. `PIECE_JSON` 이 보드 형식을 어기면 실패한다.
    pub fn new(
        mtm: MainThreadMarker,
        settings: Rc<FileSettings>,
        data_dir: &std::path::Path,
    ) -> Result<(Retained<Self>, Retained<NSStackView>), String> {
        let manifest = PieceManifest::parse(PIECE_JSON)?;
        let presentation = manifest.presentation();

        let column = NSStackView::new(mtm);
        column.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
        column.setAlignment(NSLayoutAttribute::Leading);
        column.setSpacing(8.0);
        column.setEdgeInsets(NSEdgeInsets {
            top: 14.0,
            left: 12.0,
            bottom: 12.0,
            right: 12.0,
        });
        column.setAccessibilityLabel(Some(&ns("보드 대역")));

        let label = |text: &str, bold: bool| {
            let l = NSTextField::labelWithString(&ns(text), mtm);
            let font = if bold {
                NSFont::boldSystemFontOfSize(13.0)
            } else {
                NSFont::systemFontOfSize(NSFont::smallSystemFontSize())
            };
            l.setFont(Some(&font));
            if !bold {
                l.setTextColor(Some(&NSColor::secondaryLabelColor()));
            }
            l
        };
        let separator = || {
            let b = NSBox::new(mtm);
            b.setBoxType(NSBoxType::Separator);
            b.widthAnchor()
                .constraintEqualToConstant(BOARD_WIDTH - 24.0)
                .setActive(true);
            b
        };

        // 머리: 접기 버튼과 제목.
        let collapse_button = NSButton::new(mtm);
        collapse_button.setBordered(false);
        collapse_button.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns("sidebar.left"), None)
                .as_deref(),
        );
        collapse_button.setImagePosition(NSCellImagePosition::ImageOnly);
        // SAFETY: 대상(Board)은 아래에서 붙이고, 창이 사는 동안 Host 가 소유한다.
        unsafe { collapse_button.setAction(Some(sel!(toggleCollapsed:))) };
        let title = label("사이드바 (보드 대역)", false);
        let header = NSStackView::new(mtm);
        header.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        header.setSpacing(6.0);
        header.addArrangedSubview(&collapse_button);
        header.addArrangedSubview(&title);
        column.addArrangedSubview(&header);
        let first_body = column.arrangedSubviews().len();

        // 사이드바: 보드 고정 항목 대신 이 피스 항목 하나만 그린다.
        let item = NSButton::new(mtm);
        item.setTitle(&ns(&manifest.title));
        item.setBordered(false);
        item.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        item.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &ns(presentation.sidebar_icon()),
                None,
            )
            .as_deref(),
        );
        item.setImagePosition(NSCellImagePosition::ImageLeading);
        item.setAccessibilityLabel(Some(&ns(&format!("사이드바 항목: {}", manifest.title))));
        item.setToolTip(Some(&ns(presentation.sidebar_icon())));
        column.addArrangedSubview(&item);
        let hidden_note = label("", false);
        column.addArrangedSubview(&hidden_note);
        column.addArrangedSubview(&separator());

        // 피스 설정.
        column.addArrangedSubview(&label("피스 설정", true));
        column.addArrangedSubview(&label(&manifest.title, false));
        let switch = |title: &str, action, tag: isize| {
            let b = NSButton::new(mtm);
            b.setButtonType(objc2_app_kit::NSButtonType::Switch);
            b.setTitle(&ns(title));
            // SAFETY: 대상(Board)은 아래에서 붙이고, 창이 사는 동안 Host 가 소유한다.
            unsafe { b.setAction(Some(action)) };
            b.setTag(tag);
            // 긴 제목은 열 너비 안에서 줄을 바꾼다.
            b.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
            b.setContentCompressionResistancePriority_forOrientation(
                1.0,
                objc2_app_kit::NSLayoutConstraintOrientation::Horizontal,
            );
            b.widthAnchor()
                .constraintLessThanOrEqualToConstant(BOARD_WIDTH - 24.0)
                .setActive(true);
            b
        };
        let sidebar_switch = presentation.sidebar.as_ref().map(|_| {
            let b = switch("사이드바에 표시", sel!(sidebarSwitchChanged:), -1);
            b.setAccessibilityLabel(Some(&ns(&format!("{} 사이드바에 표시", manifest.title))));
            column.addArrangedSubview(&b);
            b
        });
        let switches: Vec<_> = presentation
            .toggles()
            .iter()
            .enumerate()
            .map(|(n, t)| {
                let b = switch(&t.title, sel!(settingSwitchChanged:), n as isize);
                column.addArrangedSubview(&b);
                b
            })
            .collect();
        let status = label("", false);
        status.setTextColor(Some(&NSColor::systemRedColor()));
        column.addArrangedSubview(&status);

        let mut body: Vec<Retained<NSView>> =
            vec![Retained::into_super(Retained::into_super(title))];
        body.extend(column.arrangedSubviews().iter().skip(first_body));
        let column_width = column.widthAnchor().constraintEqualToConstant(BOARD_WIDTH);
        column_width.setActive(true);
        let layout = ColumnLayout {
            path: data_dir.join("board/layout.json"),
        };
        let collapsed = layout.collapsed();

        let board = Self::alloc(mtm).set_ivars(BoardIvars {
            manifest,
            presentation,
            settings,
            visibility: Visibility {
                path: data_dir.join("board/sidebar-visibility.json"),
            },
            item,
            hidden_note,
            sidebar_switch,
            switches,
            status,
            column: column.clone(),
            column_width,
            collapse_button,
            body,
            layout,
            collapsed: Cell::new(collapsed),
        });
        let board: Retained<Self> = unsafe { msg_send![super(board), init] };
        let i = board.ivars();
        let target: &objc2::runtime::AnyObject = board.as_ref();
        for b in i
            .sidebar_switch
            .iter()
            .chain(i.switches.iter())
            .chain([&i.collapse_button])
        {
            unsafe { b.setTarget(Some(target)) };
        }
        board.set_collapsed(collapsed);
        board.refresh();
        Ok((board, column))
    }

    /// 열을 접거나 편다. 접힌 열은 펼치기 버튼만 남은 좁은 띠다(모듈 뷰가 그만큼 넓어진다).
    fn set_collapsed(&self, collapsed: bool) {
        let i = self.ivars();
        i.collapsed.set(collapsed);
        for v in &i.body {
            v.setHidden(collapsed);
        }
        let side = if collapsed { 8.0 } else { 12.0 };
        i.column.setEdgeInsets(NSEdgeInsets {
            top: 14.0,
            left: side,
            bottom: 12.0,
            right: side,
        });
        i.column_width.setConstant(if collapsed {
            COLLAPSED_WIDTH
        } else {
            BOARD_WIDTH
        });
        let tip = ns(if collapsed {
            "보드 대역 펼치기"
        } else {
            "보드 대역 접기"
        });
        i.collapse_button.setToolTip(Some(&tip));
        i.collapse_button.setAccessibilityLabel(Some(&tip));
    }

    fn set_status(&self, text: &str) {
        self.ivars().status.setStringValue(&ns(text));
    }

    /// 저장된 값으로 스위치와 사이드바 항목을 맞춘다. 모듈이 같은 설정 파일을 바꿨을 때
    /// (예: 사이드바의 DOM 트리 버튼) 다시 부른다.
    pub fn refresh(&self) {
        let i = self.ivars();
        let state = |on: bool| {
            if on {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            }
        };
        let visible = i.presentation.sidebar_visible_by_default().map(|default| {
            i.visibility
                .load()
                .get(&i.manifest.id)
                .copied()
                .unwrap_or(default)
        });
        if let (Some(b), Some(v)) = (&i.sidebar_switch, visible) {
            b.setState(state(v));
        }
        let shown = visible.unwrap_or(false);
        // 접힌 열에서는 항목도 숨긴다(접기가 숨긴 것을 되살리지 않게).
        i.item.setHidden(!shown || i.collapsed.get());
        i.hidden_note.setStringValue(&ns(match visible {
            None => "사이드바를 선언하지 않은 피스",
            Some(false) => "사이드바에서 숨김",
            Some(true) => "",
        }));
        for (b, t) in i.switches.iter().zip(i.presentation.toggles()) {
            let value = match i.settings.read(&t.key).ok().flatten().as_deref() {
                Some("true") => true,
                Some("false") => false,
                _ => t.default_value,
            };
            b.setState(state(value));
        }
    }
}

/// 보드 열과 모듈 뷰를 가로로 놓은 창 내용.
pub fn layout(mtm: MainThreadMarker, board: &NSView, module: &NSView) -> Retained<NSView> {
    let root = NSView::new(mtm);
    let line = NSBox::new(mtm);
    line.setBoxType(NSBoxType::Separator);
    for v in [board, &line, module] {
        v.setTranslatesAutoresizingMaskIntoConstraints(false);
        root.addSubview(v);
        v.topAnchor()
            .constraintEqualToAnchor(&root.topAnchor())
            .setActive(true);
        v.bottomAnchor()
            .constraintEqualToAnchor(&root.bottomAnchor())
            .setActive(true);
    }
    board
        .leadingAnchor()
        .constraintEqualToAnchor(&root.leadingAnchor())
        .setActive(true);
    line.leadingAnchor()
        .constraintEqualToAnchor(&board.trailingAnchor())
        .setActive(true);
    line.widthAnchor()
        .constraintEqualToConstant(1.0)
        .setActive(true);
    module
        .leadingAnchor()
        .constraintEqualToAnchor(&line.trailingAnchor())
        .setActive(true);
    module
        .trailingAnchor()
        .constraintEqualToAnchor(&root.trailingAnchor())
        .setActive(true);
    root
}
