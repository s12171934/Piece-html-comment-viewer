//! AppKit 호스트. 모든 입력(뷰 명령)과 작업 결과를 메인 큐(GCD main)에서 직렬 처리한다.

use crate::{board::Board, options::Options};
use dispatch2::DispatchQueue;
use html_review::{
    open_file_command, set_folder_command, settings_keys, HtmlReviewFactory, HtmlReviewViewState,
    MODULE_ID, SURFACE_MAIN,
};
use html_review_webview::{
    view_api::{FolderPicker, ModuleViewFactory, SurfaceView},
    HtmlReviewViewFactory,
};
use module_api::*;
use module_host::{
    validate::check_view_command, validate_descriptor, FileSettings, HostResultSink, ResultQueue,
};
use objc2::{
    define_class, msg_send, rc::Retained, runtime::ProtocolObject, sel, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSBackingStoreType,
    NSMenu, NSMenuItem, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use std::{any::Any, cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc, time::Instant};

/// 장착 번호. 교체된 뷰의 송신기에서 온 명령을 거르는 데 쓴다.
type MountId = u64;

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static COMMANDS: RefCell<VecDeque<(MountId, Command, Instant)>> = const { RefCell::new(VecDeque::new()) };
}

struct Host {
    descriptor: ModuleDescriptor,
    module: Box<dyn Module>,
    view: Box<dyn SurfaceView>,
    mount: MountId,
    activation: ActivationId,
    sink: Arc<HostResultSink>,
    results: ResultQueue,
    window: Retained<NSWindow>,
    /// 보드 대역(사이드바 표시 스위치·피스 설정).
    board: Retained<Board>,
    stopped: bool,
}

/// 메인 큐에 "큐 비우기" 를 예약한다. 작업 스레드에서도 부를 수 있다.
fn schedule_drain() {
    DispatchQueue::main().exec_async(drain);
}

fn drain() {
    let commands: Vec<_> = COMMANDS.with(|c| c.borrow_mut().drain(..).collect());
    HOST.with(|h| {
        if let Some(host) = h.borrow_mut().as_mut() {
            host.process(commands);
        }
    });
}

impl Host {
    fn process(&mut self, commands: Vec<(MountId, Command, Instant)>) {
        if self.stopped {
            return;
        }
        let mut invalidate = false;
        for (mount, command, at) in commands {
            if mount != self.mount {
                eprintln!("[harness] 교체된 뷰의 명령을 버림: {}", command.action.0);
                continue;
            }
            if let Err(e) = check_view_command(&self.descriptor, SURFACE_MAIN, &command) {
                eprintln!("[harness] 명령 거절(셸 검사): {e}");
                continue;
            }
            let name = command.action.0;
            let event = ActionEvent {
                command,
                source: Source::View(SURFACE_MAIN),
                phase: Phase::Invoke,
                at,
            };
            match self.module.handle_action(event) {
                Ok(effects) => {
                    eprintln!("[harness] 명령 {name}: 효과 {}개", effects.len());
                    invalidate |= self.apply(effects);
                }
                Err(e) => {
                    eprintln!("[harness] 명령 {name} 거절(모듈): {e}");
                    self.window
                        .setSubtitle(&NSString::from_str(&format!("명령 거절: {e}")));
                }
            }
        }
        for result in self.results.drain() {
            // 셸 검사: 활성 상태와 활성화 ID 가 모두 맞아야 모듈을 부른다.
            if result.module != MODULE_ID || result.activation != self.activation {
                eprintln!("[harness] 다른 활성화의 결과를 버림");
                continue;
            }
            let request = result.request.0;
            match self.module.handle_result(result) {
                Ok(effects) => {
                    eprintln!("[harness] 결과 #{request}: 효과 {}개", effects.len());
                    invalidate |= self.apply(effects);
                }
                Err(e) => eprintln!("[harness] 결과 #{request} 처리 오류: {e}"),
            }
        }
        if invalidate {
            self.redraw();
        }
    }

    /// 효과를 검사하고 처리한다. 같은 차례의 `Invalidate` 는 한 번으로 모은다.
    fn apply(&mut self, effects: Vec<HostEffect>) -> bool {
        let mut invalidate = false;
        for effect in effects {
            match effect {
                HostEffect::Invalidate(s) if self.descriptor.surfaces.iter().any(|d| d.id == s) => {
                    invalidate = true
                }
                HostEffect::Invalidate(s) => {
                    eprintln!("[harness] 선언하지 않은 표면 `{}` 갱신 요청 거절", s.0)
                }
                _ => eprintln!("[harness] 이 하네스가 처리하지 않는 효과를 무시"),
            }
        }
        invalidate
    }

    fn redraw(&mut self) {
        let spec = self
            .descriptor
            .surfaces
            .iter()
            .find(|s| s.id == SURFACE_MAIN)
            .expect("검증된 선언");
        let state = match self.module.view_state(SURFACE_MAIN) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[harness] view_state 오류: {e}");
                return;
            }
        };
        if Any::type_id(state) != spec.state_type {
            eprintln!("[harness] 상태 타입이 선언과 다름");
            return;
        }
        if let Some(s) = state.downcast_ref::<HtmlReviewViewState>() {
            log_state(s);
        }
        if let Err(e) = self.view.update(state) {
            eprintln!("[harness] 뷰 갱신 오류: {e}");
        }
        // 모듈도 같은 설정 파일을 바꿀 수 있다(DOM 트리 버튼 → showDomTree).
        self.board.refresh();
        self.window.setSubtitle(&NSString::from_str(""));
    }

    fn stop(&mut self) {
        if self.stopped {
            return;
        }
        // 공통 정리: 결과 통로를 닫고 전달을 끊은 뒤 stop.
        self.stopped = true;
        self.sink.close();
        self.mount += 1;
        if let Err(e) = self.module.stop() {
            eprintln!("[harness] 정리 실패: {e}");
        }
        eprintln!("[harness] 모듈 정지");
    }
}

fn log_state(s: &HtmlReviewViewState) {
    let doc = s
        .document
        .as_ref()
        .map(|d| d.path.display().to_string())
        .unwrap_or_else(|| "-".into());
    eprintln!(
        "[harness] 상태 rev={} 문서={} 댓글={}/{} 대상없음={} 필터={} 검색={:?} 트리={} 주석모드={} 핀표시={} 요청={:?} 오류={}",
        s.revision,
        doc,
        s.comments.len(),
        s.total_count,
        s.missing_count,
        s.filter.as_str(),
        s.search,
        s.show_dom_tree,
        s.annotating,
        s.markers_visible,
        s.page_request.map(|r| (r.seq, r.kind)),
        s.error.as_deref().unwrap_or("-")
    );
    for row in &s.comments {
        eprintln!(
            "[harness]   - {} \"{}\" {:?} {}{}{}",
            row.id,
            row.message,
            row.anchor_status,
            row.status,
            if row.matched.is_empty() {
                String::new()
            } else {
                format!(" 일치={}", row.matched.join("·"))
            },
            if row.target_missing {
                " [대상 요소 없음]"
            } else {
                ""
            }
        );
    }
}

define_class!(
    // SAFETY: NSObject 는 하위 클래스 요건이 없고 Drop 을 구현하지 않는다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HtmlReviewHarnessDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            HOST.with(|h| {
                if let Some(host) = h.borrow_mut().as_mut() {
                    host.stop();
                    host.stop(); // 반복 정리도 안전해야 한다.
                }
            });
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

fn install_menu(app: &NSApplication, mtm: MainThreadMarker) {
    let item = |title: &str, action: Option<objc2::runtime::Sel>, key: &str| unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    };
    let bar = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&item("HTML 리뷰 하네스 종료", Some(sel!(terminate:)), "q"));
    let app_item = item("", None, "");
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);

    let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("편집"));
    edit.addItem(&item("실행 취소", Some(sel!(undo:)), "z"));
    edit.addItem(&item("오려두기", Some(sel!(cut:)), "x"));
    edit.addItem(&item("복사", Some(sel!(copy:)), "c"));
    edit.addItem(&item("붙여넣기", Some(sel!(paste:)), "v"));
    edit.addItem(&item("모두 선택", Some(sel!(selectAll:)), "a"));
    let edit_item = item("편집", None, "");
    edit_item.setSubmenu(Some(&edit));
    bar.addItem(&edit_item);
    app.setMainMenu(Some(&bar));
}

/// 셸이 주는 폴더 선택기: 창에 붙은 시트로 비동기로 연다(메인 루프를 막지 않고, 앱을 활성화하지
/// 않는다). 고르면 콜백을 부르고, 취소하면 부르지 않는다.
fn folder_picker(
    mtm: MainThreadMarker,
    window: Rc<RefCell<Option<Retained<NSWindow>>>>,
) -> FolderPicker {
    Rc::new(move |done: Box<dyn FnOnce(std::path::PathBuf)>| {
        let Some(window) = window.borrow().clone() else {
            return;
        };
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
        let handler = block2::RcBlock::new(move |response: NSModalResponse| {
            if response != NSModalResponseOK {
                eprintln!("[harness] 폴더 선택 취소");
                return;
            }
            let path = chosen
                .URL()
                .and_then(|u| u.path())
                .map(|p| std::path::PathBuf::from(p.to_string()));
            if let (Some(path), Some(done)) = (path, done.borrow_mut().take()) {
                eprintln!("[harness] 폴더 선택: {}", path.display());
                done(path);
            }
        });
        panel.beginSheetModalForWindow_completionHandler(&window, &handler);
    })
}

pub fn run(opts: Options) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("메인 스레드가 아님")?;

    // 등록: 선언 검증과 뷰 팩터리 짝짓기.
    let factory = HtmlReviewFactory::new(opts.data_dir.join("data"));
    let descriptor = factory.descriptor();
    validate_descriptor(&descriptor).map_err(|e| format!("등록 거절: {}", e.join("; ")))?;
    // 셸 역할: 폴더 선택 패널. 창보다 먼저 팩터리를 만들므로 창은 나중에 채운다.
    let picker_window: Rc<RefCell<Option<Retained<NSWindow>>>> = Rc::default();
    let view_factory = HtmlReviewViewFactory {
        folder_picker: Some(folder_picker(mtm, picker_window.clone())),
        ..Default::default()
    };
    let spec = descriptor
        .surfaces
        .iter()
        .find(|s| s.id == view_factory.surface())
        .ok_or("뷰 팩터리 표면 없음")?;
    if view_factory.module() != descriptor.id
        || view_factory.state_type() != spec.state_type
        || !matches!(
            (view_factory.kind(), &spec.kind),
            (SurfaceKind::Content, SurfaceKind::Content)
        )
    {
        return Err("뷰 팩터리가 표면 선언과 맞지 않음".into());
    }

    // 설정 범위 modules/<ModuleId>/.
    let settings = Rc::new(FileSettings::new(
        opts.data_dir.join("settings"),
        descriptor.id,
    ));
    if let Some(beside) = opts.store_beside_file {
        settings.write(
            settings_keys::STORE_BESIDE_FILE,
            if beside { "true" } else { "false" },
        )?;
    }
    eprintln!("[harness] 설정 폴더 {}", settings.dir().display());
    let (board, board_column) = Board::new(mtm, settings.clone(), &opts.data_dir)?;

    // 켜기: 새 활성화 ID, create → start.
    let activation = ActivationId(1);
    let results = ResultQueue::new(schedule_drain);
    let sink = results.sink(descriptor.id, activation);
    let mut module = factory.create()?;
    let start_effects = match module.start(ModuleContext {
        settings,
        results: sink.clone(),
    }) {
        Ok(e) => e,
        Err(e) => {
            sink.close();
            let _ = module.stop();
            return Err(format!("start 실패: {e}"));
        }
    };

    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    install_menu(&app, mtm);

    // 장착: 송신기 발급.
    let mount: MountId = 1;
    let sender = Rc::new(move |command: Command| {
        COMMANDS.with(|c| c.borrow_mut().push_back((mount, command, Instant::now())));
        schedule_drain();
    });
    let view = view_factory.create(mtm, sender.clone());

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(
                NSPoint::new(60.0, 80.0),
                if opts.board_window {
                    // 보드 창 기본 크기.
                    NSSize::new(960.0, 680.0)
                } else {
                    NSSize::new(1440.0 + crate::board::BOARD_WIDTH, 860.0)
                },
            ),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::Miniaturizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    // 키보드 탐색: 좌측 파일 → 웹뷰 → 우측 댓글 순서를 화면 배치에서 계산한다.
    window.setAutorecalculatesKeyViewLoop(true);
    *picker_window.borrow_mut() = Some(window.clone());
    window.setTitle(&NSString::from_str("HTML 리뷰 하네스"));
    // 보드는 피스 뷰의 fittingSize(필수 제약)를 표면 최소 크기로 쓴다. 계약 상한은 764 × 572 pt.
    let fitting = view.ns_view().fittingSize();
    eprintln!(
        "[harness] 모듈 최소 크기(fittingSize) {:.0} × {:.0}",
        fitting.width, fitting.height
    );
    let content = crate::board::layout(mtm, &board_column, &view.ns_view());
    window.setContentView(Some(&content));
    window.makeKeyAndOrderFront(None);
    if opts.activate {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }

    let mut host = Host {
        descriptor,
        module,
        view,
        mount,
        activation,
        sink,
        results,
        window,
        board,
        stopped: false,
    };
    if host.apply(start_effects) {
        host.redraw();
    }
    HOST.with(|h| *h.borrow_mut() = Some(host));

    // 첫 명령: 작업 폴더·파일 열기(뷰에서 온 것처럼 송신기로 보낸다).
    if let Some(folder) = &opts.folder {
        sender(set_folder_command(folder));
    }
    if let Some(html) = &opts.html {
        sender(open_file_command(html));
    }

    app.run();
    HOST.with(|h| {
        if let Some(host) = h.borrow_mut().as_mut() {
            host.stop();
        }
    });
    drop(delegate);
    Ok(())
}
