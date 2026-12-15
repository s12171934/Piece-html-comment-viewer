use block2::RcBlock;
use dispatch2::DispatchQueue;
use html_review::{
    actions, open_file_command, HtmlReviewFactory, HtmlReviewViewState, MODULE_ID, SURFACE_MAIN,
};
use html_review_webview::{
    view_api::{FolderPicker, ModuleViewFactory, SurfaceView},
    HtmlReviewViewFactory,
};
use module_api::{
    ActionEvent, ActivationId, Command, Effects, HostEffect, Module, ModuleContext,
    ModuleDescriptor, ModuleFactory, Payload, Phase, Source, SurfaceKind,
};
use module_host::{
    validate::check_view_command, validate_descriptor, FileSettings, HostResultSink, ResultQueue,
};
use objc2::{
    define_class, msg_send, rc::Retained, sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSButton, NSColor, NSModalResponseOK, NSOpenPanel, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString};
use serde::Deserialize;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::{c_char, c_void, CStr},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

thread_local! {
    static NEXT_SESSION: Cell<u64> = const { Cell::new(1) };
    static SESSIONS: RefCell<BTreeMap<u64, Session>> = const { RefCell::new(BTreeMap::new()) };
}

struct Session {
    descriptor: ModuleDescriptor,
    module: Box<dyn Module>,
    surface: Box<dyn SurfaceView>,
    activation: ActivationId,
    sink: Arc<HostResultSink>,
    results: ResultQueue,
    view: ReviewView,
    _controls: Retained<Controls>,
}

fn on_session(id: u64, action: impl FnOnce(&mut Session)) {
    SESSIONS.with(|sessions| {
        if let Some(session) = sessions.borrow_mut().get_mut(&id) {
            action(session);
        }
    });
}

fn send(id: u64, command: Command) {
    let at = Instant::now();
    DispatchQueue::main().exec_async(move || on_session(id, |session| session.handle(command, at)));
}

impl Session {
    fn new(mtm: MainThreadMarker, id: u64, data: &Path) -> Result<Self, String> {
        let factory = HtmlReviewFactory::new(data.join("data"));
        let descriptor = factory.descriptor();
        validate_descriptor(&descriptor).map_err(|errors| errors.join(", "))?;
        // 보드는 폴더 선택을 피스에 맡긴다. 패널은 장착된 뷰의 창에 시트로 붙인다.
        let host_view: Rc<RefCell<Option<Retained<NSView>>>> = Rc::default();
        let views = HtmlReviewViewFactory {
            folder_picker: Some(folder_picker(mtm, host_view.clone())),
            ..Default::default()
        };
        let compatible = descriptor.surfaces.iter().any(|surface| {
            surface.id == views.surface()
                && matches!(surface.kind, SurfaceKind::Content)
                && surface.state_type == views.state_type()
        });
        if descriptor.id != MODULE_ID || views.module() != MODULE_ID || !compatible {
            return Err("HTML 리뷰의 화면 선언을 확인할 수 없습니다.".into());
        }

        let activation = ActivationId(id);
        let results = ResultQueue::new(move || {
            DispatchQueue::main().exec_async(move || on_session(id, Session::drain));
        });
        let sink = results.sink(MODULE_ID, activation);
        let settings = Rc::new(FileSettings::new(data.join("settings"), MODULE_ID));
        let mut module = factory.create()?;
        if let Err(error) = module.start(ModuleContext {
            settings,
            results: sink.clone(),
        }) {
            sink.close();
            let _ = module.stop();
            return Err(error);
        }

        let surface = views.create(mtm, Rc::new(move |command| send(id, command)));
        let controls = Controls::new(mtm, id);
        let content = surface.ns_view();
        *host_view.borrow_mut() = Some(content.clone());
        let view = make_view(mtm, &controls, &content);
        let mut session = Self {
            descriptor,
            module,
            surface,
            activation,
            sink,
            results,
            view,
            _controls: controls,
        };
        session.render();
        Ok(session)
    }

    fn handle(&mut self, command: Command, at: Instant) {
        if let Err(error) = check_view_command(&self.descriptor, SURFACE_MAIN, &command) {
            self.set_status(&error);
            return;
        }
        let effects = self.module.handle_action(ActionEvent {
            command,
            source: Source::View(SURFACE_MAIN),
            phase: Phase::Invoke,
            at,
        });
        self.apply(effects);
    }

    fn drain(&mut self) {
        for result in self.results.drain() {
            if result.activation == self.activation && result.module == MODULE_ID {
                let effects = self.module.handle_result(result);
                self.apply(effects);
            }
        }
    }

    fn apply(&mut self, effects: Effects) {
        match effects {
            Ok(effects)
                if effects.iter().any(
                    |effect| matches!(effect, HostEffect::Invalidate(id) if *id == SURFACE_MAIN),
                ) =>
            {
                self.render()
            }
            Ok(_) => {}
            Err(error) => self.set_status(&error),
        }
    }

    fn render(&mut self) {
        let result = self.module.view_state(SURFACE_MAIN).and_then(|state| {
            self.surface.update(state)?;
            let review = state
                .downcast_ref::<HtmlReviewViewState>()
                .ok_or("HTML 리뷰 화면 상태가 올바르지 않습니다.")?;
            Ok(review.error.clone().unwrap_or_default())
        });
        self.set_status(&result.unwrap_or_else(|error| error));
    }

    fn set_status(&self, message: &str) {
        self.view
            .status
            .setStringValue(&NSString::from_str(message));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.sink.close();
        let _ = self.module.stop();
    }
}

struct ControlState {
    session: u64,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PeacePieceHtmlReviewControls"]
    #[ivars = ControlState]
    struct Controls;

    unsafe impl NSObjectProtocol for Controls {}

    impl Controls {
        #[unsafe(method(openHtml:))]
        fn open_html(&self, sender: &NSButton) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[
                NSString::from_str("html"), NSString::from_str("htm"),
            ])));
            let session = self.ivars().session;
            let selected_panel = panel.clone();
            let completion = RcBlock::new(move |response| {
                if response == NSModalResponseOK {
                    if let Some(path) = selected_panel.URL().and_then(|url| url.path()) {
                        send(session, open_file_command(Path::new(&path.to_string())));
                    }
                }
            });
            if let Some(window) = sender.window() {
                panel.beginSheetModalForWindow_completionHandler(&window, &completion);
            } else {
                panel.beginWithCompletionHandler(&completion);
            }
        }

        #[unsafe(method(closeHtml:))]
        fn close_html(&self, _sender: &NSButton) {
            send(self.ivars().session, Command { action: actions::CLOSE_FILE, payload: Payload::Empty });
        }
    }
);

/// 셸 역할의 폴더 선택기. 고르면 콜백을 부르고, 취소하면 부르지 않는다.
fn folder_picker(
    mtm: MainThreadMarker,
    host: Rc<RefCell<Option<Retained<NSView>>>>,
) -> FolderPicker {
    Rc::new(move |done: Box<dyn FnOnce(PathBuf)>| {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setAllowsMultipleSelection(false);
        panel.setPrompt(Some(&NSString::from_str("이 폴더 사용")));
        panel.setMessage(Some(&NSString::from_str(
            "HTML 파일이 있는 폴더를 고르세요(하위 폴더 포함)",
        )));
        let done = RefCell::new(Some(done));
        let chosen = panel.clone();
        let completion = RcBlock::new(move |response| {
            if response != NSModalResponseOK {
                return;
            }
            let path = chosen
                .URL()
                .and_then(|url| url.path())
                .map(|p| PathBuf::from(p.to_string()));
            if let (Some(path), Some(done)) = (path, done.borrow_mut().take()) {
                done(path);
            }
        });
        match host.borrow().as_ref().and_then(|view| view.window()) {
            Some(window) => panel.beginSheetModalForWindow_completionHandler(&window, &completion),
            None => panel.beginWithCompletionHandler(&completion),
        }
    })
}

impl Controls {
    fn new(mtm: MainThreadMarker, session: u64) -> Retained<Self> {
        let target = Self::alloc(mtm).set_ivars(ControlState { session });
        unsafe { msg_send![super(target), init] }
    }
}

struct ReviewView {
    root: Retained<NSView>,
    bar: Retained<NSStackView>,
    open: Retained<NSButton>,
    status: Retained<NSTextField>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Appearance {
    Light,
    Dark,
}

#[derive(Deserialize)]
struct BoardTheme {
    appearance: Appearance,
    background: String,
    secondary: String,
    accent: String,
}

impl ReviewView {
    fn apply_theme(&self, theme: BoardTheme) {
        let name = unsafe {
            match theme.appearance {
                Appearance::Light => NSAppearanceNameAqua,
                Appearance::Dark => NSAppearanceNameDarkAqua,
            }
        };
        self.root
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        if let (Some(layer), Some(color)) = (self.root.layer(), parse_color(&theme.background)) {
            layer.setBackgroundColor(Some(&color.CGColor()));
        }
        if let (Some(layer), Some(color)) = (self.bar.layer(), parse_color(&theme.secondary)) {
            layer.setBackgroundColor(Some(&color.CGColor()));
        }
        self.open
            .setBezelColor(parse_color(&theme.accent).as_deref());
    }
}

fn parse_color(hex: &str) -> Option<Retained<NSColor>> {
    let value = hex.strip_prefix('#')?;
    if value.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(value, 16).ok()?;
    let channel = |shift| f64::from((rgb >> shift) & 255u32) / 255.0;
    Some(NSColor::colorWithSRGBRed_green_blue_alpha(
        channel(16u32),
        channel(8u32),
        channel(0u32),
        1.0,
    ))
}

fn make_view(mtm: MainThreadMarker, target: &Controls, content: &NSView) -> ReviewView {
    let root = NSView::new(mtm);
    root.setWantsLayer(true);
    let bar = NSStackView::new(mtm);
    bar.setWantsLayer(true);
    bar.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
    bar.setSpacing(8.0);
    bar.setTranslatesAutoresizingMaskIntoConstraints(false);
    let open = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("HTML 파일 열기…"),
            Some(target),
            Some(sel!(openHtml:)),
            mtm,
        )
    };
    let close = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("파일 닫기"),
            Some(target),
            Some(sel!(closeHtml:)),
            mtm,
        )
    };
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    bar.addArrangedSubview(&open);
    bar.addArrangedSubview(&close);
    bar.addArrangedSubview(&label);
    root.addSubview(&bar);
    root.addSubview(content);
    content.setTranslatesAutoresizingMaskIntoConstraints(false);
    bar.leadingAnchor()
        .constraintEqualToAnchor_constant(&root.leadingAnchor(), 12.0)
        .setActive(true);
    bar.topAnchor()
        .constraintEqualToAnchor_constant(&root.topAnchor(), 8.0)
        .setActive(true);
    bar.trailingAnchor()
        .constraintEqualToAnchor_constant(&root.trailingAnchor(), -12.0)
        .setActive(true);
    content
        .topAnchor()
        .constraintEqualToAnchor_constant(&bar.bottomAnchor(), 8.0)
        .setActive(true);
    content
        .bottomAnchor()
        .constraintEqualToAnchor(&root.bottomAnchor())
        .setActive(true);
    content
        .leadingAnchor()
        .constraintEqualToAnchor(&root.leadingAnchor())
        .setActive(true);
    content
        .trailingAnchor()
        .constraintEqualToAnchor(&root.trailingAnchor())
        .setActive(true);
    ReviewView {
        root,
        bar,
        open,
        status: label,
    }
}

#[no_mangle]
pub extern "C" fn peace_piece_runtime_version() -> u32 {
    1
}

#[no_mangle]
pub extern "C" fn peace_piece_runtime_id() -> *const c_char {
    c"mac-html-review".as_ptr()
}

/// # Safety
/// `data_directory` must point to a valid UTF-8 C string for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn peace_piece_runtime_start(data_directory: *const c_char) -> u64 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 0;
    };
    if data_directory.is_null() {
        return 0;
    }
    let Ok(path) = (unsafe { CStr::from_ptr(data_directory) }).to_str() else {
        return 0;
    };
    let id = NEXT_SESSION.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    match Session::new(mtm, id, Path::new(path)) {
        Ok(session) => {
            SESSIONS.with(|sessions| {
                sessions.borrow_mut().insert(id, session);
            });
            id
        }
        Err(error) => {
            eprintln!("[html-review] {error}");
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn peace_piece_runtime_view(id: u64) -> *mut c_void {
    if MainThreadMarker::new().is_none() {
        return std::ptr::null_mut();
    }
    SESSIONS.with(|sessions| {
        sessions
            .borrow()
            .get(&id)
            .map_or(std::ptr::null_mut(), |session| {
                Retained::as_ptr(&session.view.root).cast_mut().cast()
            })
    })
}

/// # Safety
/// `theme` must point to a UTF-8 C string for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn peace_piece_runtime_update_theme(id: u64, theme: *const c_char) {
    if MainThreadMarker::new().is_none() || theme.is_null() {
        return;
    }
    let bytes = unsafe { CStr::from_ptr(theme) }.to_bytes();
    if let Ok(theme) = serde_json::from_slice::<BoardTheme>(bytes) {
        on_session(id, |session| session.view.apply_theme(theme));
    }
}

#[no_mangle]
pub extern "C" fn peace_piece_runtime_stop(id: u64) {
    if MainThreadMarker::new().is_some() {
        let session = SESSIONS.with(|sessions| sessions.borrow_mut().remove(&id));
        drop(session);
    }
}
