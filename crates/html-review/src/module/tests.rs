use super::*;
use crate::store::StoreKind;
use module_host::{validate_descriptor, MemorySettings};
use std::{
    fs,
    sync::Mutex,
    time::{Duration, Instant},
};

/// 작업 스레드의 결과를 모으는 가짜 통로. 셸처럼 `(ModuleId, ActivationId)` 를 붙인다.
#[derive(Default)]
struct Collect {
    results: Mutex<Vec<(RequestId, WorkOutcome)>>,
}
impl ResultSink for Collect {
    fn post(&self, request: RequestId, outcome: WorkOutcome) -> Result<(), ModuleError> {
        self.results.lock().unwrap().push((request, outcome));
        Ok(())
    }
}

struct Harness {
    module: HtmlReviewModule,
    sink: Arc<Collect>,
    root: PathBuf,
}

impl Harness {
    fn new(tag: &str, settings: &[(&str, &str)]) -> Self {
        let root =
            std::env::temp_dir().join(format!("html-review-module-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        Self::with_root(root, settings)
    }
    fn with_root(root: PathBuf, settings: &[(&str, &str)]) -> Self {
        let factory = HtmlReviewFactory::new(root.join("appdata"));
        let _ = factory.create().unwrap(); // 팩터리가 인스턴스를 만든다.
        let mut module = HtmlReviewModule::new(root.join("appdata"));
        let sink = Arc::new(Collect::default());
        module
            .start(ModuleContext {
                settings: Rc::new(MemorySettings::with(settings)),
                results: sink.clone(),
            })
            .unwrap();
        Self { module, sink, root }
    }
    fn act(&mut self, action: ActionId, payload: Payload) -> Effects {
        self.module.handle_action(ActionEvent {
            command: Command { action, payload },
            source: Source::View(SURFACE_MAIN),
            phase: Phase::Invoke,
            at: Instant::now(),
        })
    }
    fn text(&mut self, action: ActionId, text: String) -> Effects {
        self.act(action, Payload::Text(text))
    }
    /// 결과가 `n` 개 쌓일 때까지 기다렸다가 꺼낸다.
    fn wait(&self, n: usize) -> Vec<(RequestId, WorkOutcome)> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            {
                let mut r = self.sink.results.lock().unwrap();
                if r.len() >= n {
                    return r.drain(..).collect();
                }
            }
            assert!(Instant::now() < deadline, "결과 대기 시간 초과");
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn deliver(&mut self, results: Vec<(RequestId, WorkOutcome)>) -> Vec<Effects> {
        results
            .into_iter()
            .map(|(request, outcome)| {
                self.module.handle_result(WorkResult {
                    module: MODULE_ID,
                    activation: ActivationId(1),
                    request,
                    outcome,
                })
            })
            .collect()
    }
    fn pump(&mut self, n: usize) {
        let r = self.wait(n);
        for e in self.deliver(r) {
            e.unwrap();
        }
    }
    fn state(&self) -> &HtmlReviewViewState {
        self.module
            .view_state(SURFACE_MAIN)
            .unwrap()
            .downcast_ref::<HtmlReviewViewState>()
            .unwrap()
    }
    fn token(&self) -> u64 {
        self.state().document.as_ref().unwrap().token
    }
    fn html(&self, name: &str) -> PathBuf {
        let p = self.root.join(name);
        fs::write(
            &p,
            "<html><body><div data-feedback-anchor=\"card-A\">A</div></body></html>",
        )
        .unwrap();
        p
    }
}

fn record(id: &str, anchor: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "clientId": format!("c-{id}"), "type": "question", "message": format!("{id} 메모"),
        "status": "open", "projectName": "mac-html-review", "url": "/a.html", "urlPattern": null,
        "authorName": "리뷰어", "authorEmail": "r@local", "viewport": "800x600", "userAgent": "ua",
        "resolvedAt": null, "createdAt": "2026-12-15T00:00:00.000Z", "updatedAt": "2026-12-15T00:00:00.000Z",
        "annotations": [{
            "id": format!("an-{id}"), "feedbackId": id, "cssSelector": "div", "xpath": "/html/body/div",
            "textSnippet": "A", "elementTag": "DIV", "elementId": null, "textPrefix": "", "textSuffix": "",
            "fingerprint": "1:1:0", "neighborText": "", "anchorKey": anchor, "xPct": 0.1, "yPct": 0.1,
            "wPct": 0.5, "hPct": 0.5, "scrollX": 0, "scrollY": 0, "viewportW": 800, "viewportH": 600,
            "devicePixelRatio": 2, "createdAt": "2026-12-15T00:00:00.000Z"
        }],
        "comments": [], "screenshotUrl": null, "screenshotRegion": null, "diagnostics": null
    })
}

fn sync(h: &mut Harness, records: Vec<serde_json::Value>) -> Effects {
    let token = h.token();
    h.text(
        actions::SYNC_COMMENTS,
        serde_json::json!({ "token": token, "records": records }).to_string(),
    )
}

fn report(h: &mut Harness, id: &str, placement: &str) -> Effects {
    let token = h.token();
    let body = serde_json::json!({
        "token": token,
        "statuses": [{ "feedbackId": id, "annotationId": format!("an-{id}"), "annotationIndex": 0, "placement": placement }]
    });
    h.text(actions::REPORT_ANCHORS, body.to_string())
}

fn invalidates(e: &Effects) -> bool {
    matches!(e.as_deref(), Ok([HostEffect::Invalidate(s)]) if *s == SURFACE_MAIN)
}

#[test]
fn descriptor_satisfies_contract_rules() {
    let d = HtmlReviewFactory::new("/tmp/x").descriptor();
    validate_descriptor(&d).unwrap();
    assert!(d.id == MODULE_ID && d.title == "HTML 리뷰");
    assert!(d
        .menu_entry
        .as_ref()
        .is_some_and(|m| m.surface == SURFACE_MAIN));
    assert!(d
        .settings
        .iter()
        .all(|s| matches!(s.kind, SettingKind::Toggle { .. })));
    assert_eq!(d.actions.len(), actions::ALL.len());
    assert!(d
        .actions
        .iter()
        .all(|a| a.views == vec![SURFACE_MAIN] && matches!(a.trigger, Trigger::Invoke)));
    assert!(d.surfaces[0].state_type == TypeId::of::<HtmlReviewViewState>());
}

#[test]
fn open_sync_and_reopen_with_app_data_store() {
    let mut h = Harness::new("appdata", &[]);
    let doc = h.html("a.html");
    assert!(invalidates(
        &h.text(actions::OPEN_FILE, doc.display().to_string())
    ));
    assert!(h.state().loading);
    h.pump(1);
    let st = h.state();
    assert!(!st.loading && st.error.is_none());
    let dv = st.document.as_ref().unwrap();
    assert_eq!(dv.store_kind, StoreKind::AppData);
    assert!(dv
        .store_location
        .starts_with(h.root.join("appdata/documents")));
    assert!(dv.records.is_empty());

    assert!(invalidates(&sync(&mut h, vec![record("fb-1", "card-A")])));
    h.pump(1);
    let location = h.state().document.as_ref().unwrap().store_location.clone();
    let saved: CommentFile = serde_json::from_str(&fs::read_to_string(&location).unwrap()).unwrap();
    assert_eq!(
        saved.comments[0].annotations[0].anchor_key.as_deref(),
        Some("card-A")
    );
    assert_eq!(saved.document.path, doc.display().to_string());
    assert_eq!(saved.document.content_hash.len(), 64);
    assert!(!h.root.join("a.html.comments.json").exists());

    // 다시 열면 복원된다.
    let root = h.root.clone();
    h.module.stop().unwrap();
    let mut h2 = Harness::with_root(root, &[]);
    h2.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h2.pump(1);
    let st = h2.state();
    assert_eq!(st.comments.len(), 1);
    assert_eq!(st.comments[0].message, "fb-1 메모");
    assert!(st
        .document
        .as_ref()
        .unwrap()
        .records_json()
        .contains("card-A"));
}

#[test]
fn sidecar_store_selected_by_toggle() {
    let mut h = Harness::new("sidecar", &[(settings_keys::STORE_BESIDE_FILE, "true")]);
    let doc = h.html("b.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.pump(1);
    assert_eq!(
        h.state().document.as_ref().unwrap().store_kind,
        StoreKind::Sidecar
    );
    sync(
        &mut h,
        vec![record("fb-1", "card-A"), record("fb-2", "card-B")],
    )
    .unwrap();
    h.pump(1);
    let side = h.root.join("b.html.comments.json");
    let saved: CommentFile = serde_json::from_str(&fs::read_to_string(side).unwrap()).unwrap();
    assert_eq!(saved.comments.len(), 2);

    // 단건 수정·삭제.
    let token = h.token();
    let mut changed = record("fb-2", "card-B");
    changed["message"] = "수정함".into();
    h.text(
        actions::UPSERT_COMMENT,
        serde_json::json!({"token": token, "record": changed}).to_string(),
    )
    .unwrap();
    h.text(
        actions::DELETE_COMMENT,
        serde_json::json!({"token": token, "id": "fb-1"}).to_string(),
    )
    .unwrap();
    h.pump(2);
    let saved: CommentFile =
        serde_json::from_str(&fs::read_to_string(h.root.join("b.html.comments.json")).unwrap())
            .unwrap();
    assert_eq!(saved.comments.len(), 1);
    assert_eq!(saved.comments[0].message, "수정함");
    assert!(h
        .text(
            actions::DELETE_COMMENT,
            serde_json::json!({"token": token, "id": "nope"}).to_string()
        )
        .is_err());
}

#[test]
fn anchor_reports_update_missing_count_and_persist() {
    let mut h = Harness::new("anchors", &[]);
    let doc = h.html("c.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.pump(1);
    sync(
        &mut h,
        vec![record("fb-1", "card-A"), record("fb-2", "dyn")],
    )
    .unwrap();
    h.pump(1);
    assert_eq!(h.state().comments[1].anchor_status, AnchorStatus::Unknown);

    assert!(invalidates(&report(&mut h, "fb-2", "missing")));
    h.pump(1);
    let st = h.state();
    assert_eq!(st.missing_count, 1);
    assert!(st.comments[1].target_missing && !st.comments[0].target_missing);
    let location = st.document.as_ref().unwrap().store_location.clone();
    let saved: CommentFile = serde_json::from_str(&fs::read_to_string(&location).unwrap()).unwrap();
    let state = saved.comments[1].anchor_state.clone().unwrap();
    assert_eq!(state.status, AnchorStatus::Missing);
    assert!(state.checked_at.ends_with('Z'));

    // 같은 상태의 반복 보고는 아무것도 바꾸지 않는다.
    assert!(matches!(
        report(&mut h, "fb-2", "missing").as_deref(),
        Ok([])
    ));

    // 위젯 스냅샷에 anchorState 가 없어도 마지막 상태를 유지한다.
    sync(
        &mut h,
        vec![record("fb-1", "card-A"), record("fb-2", "dyn")],
    )
    .unwrap();
    h.pump(1);
    assert_eq!(h.state().missing_count, 1);

    // 다시 생기면 해제.
    report(&mut h, "fb-2", "placed").unwrap();
    h.pump(1);
    assert_eq!(h.state().missing_count, 0);
    assert_eq!(h.state().comments[1].anchor_status, AnchorStatus::Present);

    // display:none 은 대상 없음이 아니다.
    report(&mut h, "fb-2", "hidden").unwrap();
    h.pump(1);
    assert_eq!(h.state().missing_count, 0);
    assert_eq!(h.state().comments[1].anchor_status, AnchorStatus::Hidden);
}

#[test]
fn show_missing_toggle_hides_label_but_keeps_count() {
    let mut h = Harness::new("toggle", &[(settings_keys::SHOW_MISSING_TARGETS, "false")]);
    let doc = h.html("d.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.pump(1);
    sync(&mut h, vec![record("fb-1", "x")]).unwrap();
    h.pump(1);
    report(&mut h, "fb-1", "missing").unwrap();
    h.pump(1);
    let st = h.state();
    assert!(!st.show_missing_targets && !st.comments[0].target_missing);
    assert_eq!(st.missing_count, 1);
}

#[test]
fn superseded_and_duplicate_results_are_discarded() {
    let mut h = Harness::new("supersede", &[]);
    let a = h.html("a.html");
    let b = h.html("b.html");
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.text(actions::OPEN_FILE, b.display().to_string()).unwrap();
    let mut results = h.wait(2);
    results.sort_by_key(|(r, _)| r.0);
    let (first, second) = (results.remove(0), results.remove(0));
    let (second_req, first_req) = (second.0, first.0);

    // A(대체됨)의 결과: 빈 효과, 상태 변화 없음.
    let rev = h.state().revision;
    let e = h.deliver(vec![first]);
    assert!(matches!(e[0].as_deref(), Ok([])));
    assert_eq!(h.state().revision, rev);
    assert!(h.state().document.is_none() && h.state().loading);

    // B 는 적용된다.
    let e = h.deliver(vec![second]);
    assert!(invalidates(&e[0]));
    assert!(same_document(
        &h.state().document.as_ref().unwrap().path,
        &b
    ));

    // 같은 요청을 두 번 전달해도 한 번만 소비한다.
    for req in [second_req, first_req] {
        let dup = h.module.handle_result(WorkResult {
            module: MODULE_ID,
            activation: ActivationId(1),
            request: req,
            outcome: Err("늦은 결과".into()),
        });
        assert!(matches!(dup.as_deref(), Ok([])));
    }
    assert!(h.state().error.is_none());

    // 저장도 마지막 요청만 반영한다: 앞선 저장 실패가 와도 오류를 표시하지 않는다.
    sync(&mut h, vec![record("fb-1", "k")]).unwrap();
    sync(&mut h, vec![record("fb-1", "k"), record("fb-2", "k")]).unwrap();
    let mut saves = h.wait(2);
    saves.sort_by_key(|(r, _)| r.0);
    let older = saves.remove(0).0;
    let e = h.module.handle_result(WorkResult {
        module: MODULE_ID,
        activation: ActivationId(1),
        request: older,
        outcome: Err("디스크 가득".into()),
    });
    assert!(matches!(e.as_deref(), Ok([])));
    assert!(h.state().error.is_none());
}

#[test]
fn stale_document_token_is_rejected() {
    let mut h = Harness::new("token", &[]);
    let a = h.html("a.html");
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.pump(1);
    let old = h.token();
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.pump(1);
    assert_ne!(old, h.token());
    let body = serde_json::json!({ "token": old, "records": [] }).to_string();
    assert!(h.text(actions::SYNC_COMMENTS, body).is_err());
    assert!(h.text(actions::SYNC_COMMENTS, "{bad".into()).is_err());
    assert!(h.act(actions::SYNC_COMMENTS, Payload::Empty).is_err());
}

#[test]
fn open_errors_are_shown_and_selection_works() {
    let mut h = Harness::new("errors", &[]);
    assert!(h.text(actions::OPEN_FILE, "  ".into()).is_err());
    h.text(
        actions::OPEN_FILE,
        h.root.join("missing.html").display().to_string(),
    )
    .unwrap();
    h.pump(1);
    assert!(h
        .state()
        .error
        .as_deref()
        .is_some_and(|e| e.contains("열기 실패")));

    let doc = h.html("e.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.pump(1);
    assert!(h.state().error.is_none());
    h.text(actions::SELECT_COMMENT, "fb-9".into()).unwrap();
    assert_eq!(h.state().selected.as_deref(), Some("fb-9"));
    h.text(actions::SELECT_COMMENT, String::new()).unwrap();
    assert!(h.state().selected.is_none());
    assert!(invalidates(&h.act(actions::CLOSE_FILE, Payload::Empty)));
    assert!(h.state().document.is_none());
    assert!(h.module.view_state(SurfaceId("other")).is_err());
}

#[test]
fn stop_is_repeatable_and_blocks_further_actions() {
    let mut h = Harness::new("stop", &[]);
    let doc = h.html("f.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.module.stop().unwrap();
    h.module.stop().unwrap();
    assert!(h
        .text(actions::OPEN_FILE, doc.display().to_string())
        .is_err());
    // 정지 전에 보낸 작업의 늦은 결과는 상태를 바꾸지 않는다.
    let late = h.wait(1);
    let e = h.deliver(late);
    assert!(matches!(e[0].as_deref(), Ok([])));

    // 시작 전 정지도 안전하다.
    let mut fresh = HtmlReviewModule::new(h.root.clone());
    fresh.stop().unwrap();
    fresh.stop().unwrap();
}

// ---------------------------------------------------------------------------
// 셸 통합 조건(contract-fit)
// ---------------------------------------------------------------------------

/// 셸처럼 팩터리에서 만든 트레이트 객체를 시작한다.
fn start_boxed(factory: &dyn ModuleFactory, sink: Arc<Collect>) -> Box<dyn Module> {
    let mut m = factory.create().unwrap();
    m.start(ModuleContext {
        settings: Rc::new(MemorySettings::default()),
        results: sink,
    })
    .unwrap();
    m
}

fn invoke(m: &mut dyn Module, source: Source, action: ActionId, payload: Payload) -> Effects {
    m.handle_action(ActionEvent {
        command: Command { action, payload },
        source,
        phase: Phase::Invoke,
        at: Instant::now(),
    })
}

fn wait_on(sink: &Collect, n: usize) -> Vec<(RequestId, WorkOutcome)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        {
            let mut r = sink.results.lock().unwrap();
            if r.len() >= n {
                return r.drain(..).collect();
            }
        }
        assert!(Instant::now() < deadline, "결과 대기 시간 초과");
        thread::sleep(Duration::from_millis(5));
    }
}

fn deliver_to(m: &mut dyn Module, results: Vec<(RequestId, WorkOutcome)>) -> Vec<Effects> {
    results
        .into_iter()
        .map(|(request, outcome)| {
            m.handle_result(WorkResult {
                module: MODULE_ID,
                activation: ActivationId(1),
                request,
                outcome,
            })
        })
        .collect()
}

fn view_of(m: &dyn Module) -> &HtmlReviewViewState {
    m.view_state(SURFACE_MAIN)
        .unwrap()
        .downcast_ref::<HtmlReviewViewState>()
        .unwrap()
}

#[test]
fn factory_and_module_are_object_safe_trait_objects() {
    // 셸은 서로 다른 구현을 Box<dyn …> 로 보관한다.
    let factories: Vec<Box<dyn ModuleFactory>> = vec![HtmlReviewFactory::boxed("/tmp/x")];
    let module: Box<dyn Module> = factories[0].create().unwrap();
    drop(module);
    assert!(factories[0].descriptor().id == MODULE_ID);
}

#[test]
fn descriptor_is_fixed_and_acquires_no_resources() {
    let root = std::env::temp_dir().join(format!("html-review-desc-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let f = HtmlReviewFactory::new(&root);
    let (a, b) = (f.descriptor(), f.descriptor());
    let ids = |d: &ModuleDescriptor| {
        (
            d.id.0,
            d.title,
            d.actions.iter().map(|a| a.id.0).collect::<Vec<_>>(),
            d.settings.iter().map(|s| s.key).collect::<Vec<_>>(),
            d.surfaces.iter().map(|s| s.id.0).collect::<Vec<_>>(),
            d.bindings.len(),
        )
    };
    assert_eq!(ids(&a), ids(&b));
    // create 도 파일을 만들지 않는다(자원은 start·명령에서 획득).
    let _m = f.create().unwrap();
    assert!(
        !root.exists(),
        "descriptor/create 가 데이터 폴더를 만들면 안 됨"
    );
}

#[test]
fn view_factory_pairing_and_state_type_match() {
    let d = HtmlReviewFactory::new("/tmp/x").descriptor();
    let spec = module_host::ViewFactorySpec {
        module: MODULE_ID,
        surface: SURFACE_MAIN,
        kind: SurfaceKind::Content,
        state_type: TypeId::of::<HtmlReviewViewState>(),
    };
    module_host::check_view_factories(&d, &[spec]).unwrap();

    // view_state 가 돌려주는 구체 타입이 선언한 state_type 과 같다(시작 전·후 모두).
    let m = HtmlReviewFactory::new("/tmp/x").create().unwrap();
    let declared = d.surfaces[0].state_type;
    assert!(std::any::Any::type_id(m.view_state(SURFACE_MAIN).unwrap()) == declared);
    assert!(m.view_state(SurfaceId("nope")).is_err());
}

#[test]
fn start_is_once_per_instance_and_restart_needs_new_instance() {
    let f = HtmlReviewFactory::new(std::env::temp_dir().join("html-review-restart"));
    let sink = Arc::new(Collect::default());
    let mut m = start_boxed(&f, sink.clone());
    let cx = || ModuleContext {
        settings: Rc::new(MemorySettings::default()),
        results: sink.clone(),
    };
    assert!(m.start(cx()).is_err(), "두 번째 start 는 거절");
    m.stop().unwrap();
    assert!(m.start(cx()).is_err(), "정지한 인스턴스 재시작 거절");
    m.stop().unwrap();
    // 새 인스턴스는 시작된다.
    let mut fresh = start_boxed(&f, sink);
    fresh.stop().unwrap();
}

#[test]
fn every_effect_targets_own_surface_and_never_moves_focus() {
    let h = Harness::new("effects", &[]);
    let d = HtmlReviewFactory::new(h.root.join("appdata")).descriptor();
    let mut h = h;
    let doc = h.html("e.html");
    let mut all: Vec<Effects> = Vec::new();
    all.push(h.text(actions::OPEN_FILE, doc.display().to_string()));
    let r = h.wait(1);
    all.extend(h.deliver(r));
    all.push(sync(&mut h, vec![record("fb-1", "card-A")]));
    let r = h.wait(1);
    all.extend(h.deliver(r));
    all.push(report(&mut h, "fb-1", "missing"));
    all.push(h.text(actions::SELECT_COMMENT, "fb-1".into()));
    all.push(h.act(actions::CLOSE_FILE, Payload::Empty));
    for effects in all {
        for e in effects.unwrap() {
            module_host::check_effect(&d, &e).unwrap();
            assert!(
                !matches!(e, HostEffect::Show(_, DisplayPolicy::RequestFocus)),
                "모듈은 스스로 포커스를 요청하지 않는다"
            );
        }
    }
}

#[test]
fn app_menu_binding_closes_document() {
    let mut h = Harness::new("menu", &[]);
    let d = HtmlReviewFactory::new(h.root.join("appdata")).descriptor();
    // 메뉴 연결은 자기 모듈의 Invoke 명령과 고정 인자만 가리킨다.
    assert!(d.bindings.iter().any(|b| matches!(
        b,
        Binding::Menu(Command { action, payload: Payload::Empty }) if *action == actions::CLOSE_FILE
    )));
    let doc = h.html("m.html");
    h.text(actions::OPEN_FILE, doc.display().to_string())
        .unwrap();
    h.pump(1);
    assert!(h.state().document.is_some());
    let e = invoke(
        &mut h.module,
        Source::Menu,
        actions::CLOSE_FILE,
        Payload::Empty,
    );
    assert!(invalidates(&e));
    assert!(h.state().document.is_none());
}

#[test]
fn reactivation_reads_what_previous_instance_saved() {
    // 끄기 직전의 저장이 다음 활성화의 첫 읽기보다 먼저 끝나야 한다(작업 스레드끼리 순서 보장).
    let root = std::env::temp_dir().join(format!("html-review-lane-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let root = fs::canonicalize(root).unwrap();
    let doc = root.join("l.html");
    fs::write(&doc, "<html><body>x</body></html>").unwrap();
    let f = HtmlReviewFactory::new(root.join("appdata"));

    for round in 0..20 {
        let sink = Arc::new(Collect::default());
        let mut a = start_boxed(&f, sink.clone());
        invoke(
            &mut *a,
            Source::View(SURFACE_MAIN),
            actions::OPEN_FILE,
            Payload::Text(doc.display().to_string()),
        )
        .unwrap();
        let r = wait_on(&sink, 1);
        deliver_to(&mut *a, r);
        let token = view_of(&*a).document.as_ref().unwrap().token;
        let id = format!("fb-{round}");
        let body = serde_json::json!({ "token": token, "records": [record(&id, "k")] });
        invoke(
            &mut *a,
            Source::View(SURFACE_MAIN),
            actions::SYNC_COMMENTS,
            Payload::Text(body.to_string()),
        )
        .unwrap();
        // 저장 결과를 기다리지 않고 바로 끄고 다시 켠다.
        a.stop().unwrap();
        drop(a);

        let sink2 = Arc::new(Collect::default());
        let mut b = start_boxed(&f, sink2.clone());
        invoke(
            &mut *b,
            Source::View(SURFACE_MAIN),
            actions::OPEN_FILE,
            Payload::Text(doc.display().to_string()),
        )
        .unwrap();
        let r = wait_on(&sink2, 1);
        deliver_to(&mut *b, r);
        let ids: Vec<_> = view_of(&*b).comments.iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, vec![id], "round {round}");
        b.stop().unwrap();
    }
}

#[test]
fn piece_manifest_matches_module_declaration() {
    // 보드의 piece.json 규칙(module-contract.md "피스 저장소 선언"·"사이드바와 피스 설정",
    // prototype PieceInstaller.swift `PieceManifest.isValid`, PiecePresentation.swift)은
    // module_host::piece 가 옮겨 놓았다. 여기서는 저장소의 실제 파일과 모듈 선언을 맞춰 본다.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let raw = fs::read_to_string(repo.join("piece.json")).expect("저장소 루트에 piece.json");
    assert!((1..=65_536).contains(&raw.len()));
    let m = module_host::PieceManifest::parse(&raw).expect("보드 형식");
    let d = HtmlReviewFactory::new("/tmp/x").descriptor();
    assert_eq!(m.id, d.id.0, "피스 id 와 ModuleId 가 같아야 함");
    assert_eq!(m.title, d.title);
    assert!(
        m.version.is_some(),
        "main 에 머지할 때마다 패치 자리를 올린다"
    );
    assert!(fs::metadata(repo.join(&m.entry_point)).unwrap().is_file());
    // 보드는 v<version> 태그 릴리스의 runtimeRelease.asset 을 받아 장착하고, 받지 못하면
    // runtimeBuild.manifestPath 의 Cargo.toml 을 빌드한다(계약 "실행 파일 배포"). 둘 다 유지한다.
    let release = m.runtime_release.as_ref().expect("runtimeRelease");
    assert!(release.is_valid());
    let workflow = fs::read_to_string(repo.join(".github/workflows/piece-release.yml"))
        .expect("릴리스 워크플로(.github/workflows/piece-release.yml)");
    assert!(workflow.contains("runtimeRelease.asset") && workflow.contains("tags: [\"v*\"]"));
    let build = m.runtime_build.as_ref().expect("runtimeBuild");
    let cargo = fs::read_to_string(repo.join(&build.manifest_path)).unwrap();
    assert!(cargo.contains("crate-type = [\"cdylib\"]"));
    // presentation 은 모듈 선언에서 만든 것(piece-presentation 출력)과 같다: 사이드바 항목이 있으면
    // sidebar 를 선언하고, 설정 토글은 모듈 settings 와 키·제목·기본값이 같다.
    let expected = module_host::PiecePresentation::from_descriptor(&d, crate::SIDEBAR_ICON);
    assert_eq!(m.presentation(), expected);
    assert_eq!(m.presentation().sidebar_visible_by_default(), Some(true));
    // 보드 계약에 없는 이전 형식(최상위 settings, sidebar.* 예약 키)을 남기지 않는다.
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(v.get("settings").is_none() && v.get("runtimeArtifact").is_none());
}

fn report_annotation(h: &mut Harness, active: bool) -> Effects {
    let token = h.token();
    h.text(
        actions::REPORT_ANNOTATION,
        serde_json::json!({ "token": token, "active": active }).to_string(),
    )
}

#[test]
fn sidebar_controls_drive_the_page_through_requests() {
    let mut h = Harness::new("sidebar", &[]);
    // 문서가 없으면 페이지 조작 명령은 거절된다.
    assert!(h.act(actions::TOGGLE_ANNOTATION, Payload::Empty).is_err());
    assert!(h.act(actions::TOGGLE_MARKERS, Payload::Empty).is_err());
    let path = h.html("s.html");
    h.text(actions::OPEN_FILE, path.display().to_string())
        .unwrap();
    h.pump(1);
    assert!(!h.state().annotating && h.state().markers_visible);
    assert_eq!(h.state().page_request, None);

    // 새 댓글: 시작 요청만 남고, 상태는 페이지 보고 전까지 그대로다.
    assert!(invalidates(
        &h.act(actions::TOGGLE_ANNOTATION, Payload::Empty)
    ));
    let first = h.state().page_request.unwrap();
    assert_eq!(first.kind, PageRequestKind::StartAnnotation);
    assert!(!h.state().annotating);

    assert!(invalidates(&report_annotation(&mut h, true)));
    assert!(h.state().annotating);
    // 같은 보고는 다시 그리지 않는다.
    assert!(report_annotation(&mut h, true).unwrap().is_empty());

    // 주석 모드에서 누르면 취소 요청(새 번호).
    h.act(actions::TOGGLE_ANNOTATION, Payload::Empty).unwrap();
    let second = h.state().page_request.unwrap();
    assert_eq!(second.kind, PageRequestKind::CancelAnnotation);
    assert!(second.seq > first.seq);

    // 페이지에서 Esc 로 끝나도 보고 하나로 버튼 상태가 돌아온다.
    report_annotation(&mut h, false).unwrap();
    assert!(!h.state().annotating);

    // 핀 표시 전환.
    h.act(actions::TOGGLE_MARKERS, Payload::Empty).unwrap();
    assert!(!h.state().markers_visible);

    // 다른 문서 토큰의 보고는 거절된다.
    let stale = serde_json::json!({ "token": h.token() + 9, "active": true }).to_string();
    assert!(h.text(actions::REPORT_ANNOTATION, stale).is_err());

    // 다시 열면 페이지 상태가 처음으로 돌아간다.
    report_annotation(&mut h, true).unwrap();
    h.text(actions::OPEN_FILE, path.display().to_string())
        .unwrap();
    h.pump(1);
    let s = h.state();
    assert!(!s.annotating && s.markers_visible && s.page_request.is_none());
}

#[test]
fn sidebar_list_filter_search_order_status_and_dom_tree() {
    let mut h = Harness::new("list", &[]);
    let path = h.html("l.html");
    h.text(actions::OPEN_FILE, path.display().to_string())
        .unwrap();
    h.pump(1);
    sync(
        &mut h,
        vec![record("fb-1", "card-A"), record("fb-2", "card-B")],
    )
    .unwrap();
    h.pump(1);
    report(&mut h, "fb-2", "missing").unwrap();
    h.pump(1);
    let token = h.token();
    let s = h.state();
    assert_eq!((s.total_count, s.present_count, s.missing_count), (2, 0, 1));

    // 문서 순서 보고 → 정렬, 같은 보고는 다시 그리지 않는다.
    let order =
        serde_json::json!({"token": token, "order": [{"id": "fb-1", "index": 3}]}).to_string();
    assert!(invalidates(&h.text(actions::REPORT_ORDER, order.clone())));
    assert!(h.text(actions::REPORT_ORDER, order).unwrap().is_empty());
    let ids: Vec<_> = h.state().comments.iter().map(|r| r.id.clone()).collect();
    assert_eq!(ids, ["fb-1", "fb-2"], "대상 없음은 아래");

    // 필터와 검색(AND).
    h.text(actions::SET_COMMENT_FILTER, "missing".into())
        .unwrap();
    assert_eq!(h.state().comments.len(), 1);
    assert!(h.text(actions::SET_COMMENT_FILTER, "bogus".into()).is_err());
    h.text(actions::SET_COMMENT_FILTER, "all".into()).unwrap();
    h.text(actions::SET_COMMENT_SEARCH, "FB-1 메모".into())
        .unwrap();
    let s = h.state();
    assert_eq!(s.comments.len(), 1);
    assert_eq!(s.comments[0].matched, ["본문"]);
    h.text(actions::SET_COMMENT_SEARCH, String::new()).unwrap();

    // 사이드바의 해결 → 저장, 페이지 재주입 번호 증가.
    let sync_before = h.state().records_sync;
    let body = serde_json::json!({"token": token, "id": "fb-1", "status": "resolved"}).to_string();
    h.text(actions::SET_COMMENT_STATUS, body).unwrap();
    h.pump(1);
    let s = h.state();
    assert!(s.records_sync > sync_before);
    let rec = &s.document.as_ref().unwrap().records;
    let fb1 = rec.iter().find(|c| c.id == "fb-1").unwrap();
    assert_eq!(fb1.status, "resolved");
    assert!(fb1.resolved_at.is_some());
    let bad = serde_json::json!({"token": token, "id": "fb-1", "status": "gone"}).to_string();
    assert!(h.text(actions::SET_COMMENT_STATUS, bad).is_err());

    // DOM 트리 표시는 설정에 저장된다.
    assert!(!h.state().show_dom_tree);
    h.act(actions::TOGGLE_DOM_TREE, Payload::Empty).unwrap();
    assert!(h.state().show_dom_tree);
    h.act(actions::TOGGLE_DOM_TREE, Payload::Empty).unwrap();
    assert!(!h.state().show_dom_tree);
}

// ---------------------------------------------------------------------------
// 작업 폴더(좌측 사이드바)
// ---------------------------------------------------------------------------

#[test]
fn folder_scan_lists_html_files_with_counts_and_restores_next_activation() {
    let mut h = Harness::new("folder", &[]);
    let site = h.root.join("site");
    fs::create_dir_all(site.join("sub")).unwrap();
    fs::create_dir_all(site.join("node_modules/x")).unwrap();
    for f in ["a.html", "sub/b.htm", "node_modules/x/c.html", "readme.md"] {
        fs::write(
            site.join(f),
            "<html><body><div data-feedback-anchor=\"card-A\">A</div></body></html>",
        )
        .unwrap();
    }
    // 시작 때는 기록이 없으므로 결과가 오지 않는다. 폴더를 고르면 기록 저장 + 스캔.
    assert!(invalidates(
        &h.text(actions::SET_FOLDER, site.display().to_string())
    ));
    assert!(h.state().folder.as_ref().unwrap().scanning);
    h.pump(2);
    let f = h.state().folder.clone().unwrap();
    assert!(!f.scanning && f.error.is_none());
    let rel: Vec<_> = f.files.iter().map(|f| f.relative.as_str()).collect();
    assert_eq!(rel, vec!["a.html", "sub/b.htm"]);
    assert!(f.files.iter().all(|f| !f.open && f.comments == 0));

    // 파일 열기 → 목록에 열린 파일 표시, 댓글을 달면 개수가 바로 반영된다.
    let a = f.files[0].path.clone();
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.pump(1); // 열기
    h.pump(1); // 열기 뒤 다시 스캔
    sync(
        &mut h,
        vec![record("fb-1", "card-A"), record("fb-2", "card-A")],
    )
    .unwrap();
    report(&mut h, "fb-2", "missing").unwrap();
    let f = h.state().folder.clone().unwrap();
    assert!(f.files[0].open && f.files[0].comments == 2 && f.files[0].missing == 1);
    h.pump(2); // 저장 두 번

    // 다른 파일로 바꾸면 a 의 개수는 저장 파일에서 다시 읽은 값이다(파일별 분리).
    let b = f.files[1].path.clone();
    h.text(actions::OPEN_FILE, b.display().to_string()).unwrap();
    h.pump(1);
    h.pump(1);
    let f = h.state().folder.clone().unwrap();
    assert_eq!(
        (f.files[0].open, f.files[0].comments, f.files[0].missing),
        (false, 2, 1)
    );
    assert_eq!((f.files[1].open, f.files[1].comments), (true, 0));
    assert!(h.state().comments.is_empty(), "b 에는 a 의 댓글이 없다");

    // 새 파일은 새로고침에서 보인다. 늦게 온 이전 스캔은 버린다.
    fs::write(site.join("new.html"), "<p>n</p>").unwrap();
    h.act(actions::REFRESH_FOLDER, Payload::Empty).unwrap();
    let stale = h.wait(1);
    h.act(actions::REFRESH_FOLDER, Payload::Empty).unwrap();
    for e in h.deliver(stale) {
        assert_eq!(e.unwrap().len(), 0, "대체된 스캔 결과는 버림");
    }
    h.pump(1);
    let rel: Vec<_> = h
        .state()
        .folder
        .as_ref()
        .unwrap()
        .files
        .iter()
        .map(|f| f.relative.clone())
        .collect();
    assert_eq!(rel, vec!["a.html", "new.html", "sub/b.htm"]);

    // 다음 활성화: 기록에서 폴더를 복원하고 다시 훑는다(설정 범위가 아니라 기능 데이터 폴더).
    h.module.stop().unwrap();
    assert!(h.root.join("appdata/workspace.json").exists());
    let mut h2 = Harness::with_root(h.root.clone(), &[]);
    h2.pump(1); // 기록 읽기
    assert!(h2.state().folder.as_ref().unwrap().scanning);
    h2.pump(1); // 스캔
    assert_eq!(h2.state().folder.as_ref().unwrap().files.len(), 3);

    // 폴더 비우기, 없는 폴더는 오류로 보인다.
    h2.text(
        actions::SET_FOLDER,
        h2.root.join("nope").display().to_string(),
    )
    .unwrap();
    h2.pump(2);
    let f = h2.state().folder.clone().unwrap();
    assert!(f.error.is_some() && f.files.is_empty());
    h2.text(actions::SET_FOLDER, String::new()).unwrap();
    assert!(h2.state().folder.is_none());
    assert!(h2.act(actions::REFRESH_FOLDER, Payload::Empty).is_err());
    h2.pump(1);
}

#[test]
fn layout_is_recorded_beside_the_folder_and_restored_next_activation() {
    let mut h = Harness::new("layout", &[]);
    assert!(h.state().layout.is_none(), "기록이 없으면 어댑터 기본값");
    let layout = crate::PaneLayout {
        left_width: 300.0,
        right_width: 9999.0, // 최대로 고쳐 받는다
        left_collapsed: true,
        ..Default::default()
    };
    assert!(invalidates(&h.act(
        actions::SET_LAYOUT,
        crate::set_layout_command(&layout).payload
    )));
    let got = h.state().layout.unwrap();
    assert_eq!(got.right_width, crate::PaneLayout::RIGHT_MAX);
    assert!(got.left_collapsed);
    h.pump(1); // 기록 쓰기
               // 같은 값은 다시 쓰지 않는다.
    assert!(h
        .act(actions::SET_LAYOUT, crate::set_layout_command(&got).payload)
        .unwrap()
        .is_empty());
    assert!(h.text(actions::SET_LAYOUT, "not json".into()).is_err());

    // 폴더를 고르면 배치는 기록에 그대로 남는다(합쳐 쓰기).
    let site = h.root.join("site");
    fs::create_dir_all(&site).unwrap();
    h.text(actions::SET_FOLDER, site.display().to_string())
        .unwrap();
    h.pump(2);
    h.module.stop().unwrap();

    let mut h2 = Harness::with_root(h.root.clone(), &[]);
    h2.pump(1); // 기록 읽기
    assert_eq!(h2.state().layout, Some(got));
    assert!(h2.state().folder.is_some());
}

#[test]
fn wrap_text_writes_the_inline_region_into_the_html_file() {
    let mut h = Harness::new("wrap", &[]);
    let a = h.root.join("a.html");
    fs::write(
        &a,
        "<html><body>\n  <p>첫 문장. 고칠 부분이 여기 있다.</p>\n</body></html>",
    )
    .unwrap();
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.pump(1);
    let before = h.state().document.as_ref().unwrap().content_hash.clone();
    let node = "첫 문장. 고칠 부분이 여기 있다.";
    let start = "첫 문장. ".encode_utf16().count();
    let end = start + "고칠 부분".encode_utf16().count();
    let body = serde_json::json!({
        "token": h.token(), "nodeText": node, "ordinal": 0, "start": start, "end": end, "key": "hr-k1",
    });
    // 파일을 쓰는 동안 화면은 바꾸지 않는다.
    assert!(h
        .text(actions::WRAP_TEXT, body.to_string())
        .unwrap()
        .is_empty());
    h.pump(1); // 감싸기 → 이어서 댓글 파일 저장(문서 해시 갱신)
    h.pump(1);
    assert_eq!(
        fs::read_to_string(&a).unwrap(),
        "<html><body>\n  <p>첫 문장. <span data-feedback-anchor=\"hr-k1\">고칠 부분</span>이 여기 있다.</p>\n</body></html>"
    );
    assert!(h.state().error.is_none());
    // 문서 해시는 다음 화면 갱신에 반영된다.
    h.act(actions::SELECT_COMMENT, Payload::Text(String::new()))
        .unwrap();
    assert_ne!(h.state().document.as_ref().unwrap().content_hash, before);

    // 원본에 없는 텍스트는 파일을 바꾸지 않고 오류로 보인다.
    let missing = serde_json::json!({
        "token": h.token(), "nodeText": "없는 문장", "ordinal": 0, "start": 0, "end": 2, "key": "hr-k2",
    });
    h.text(actions::WRAP_TEXT, missing.to_string()).unwrap();
    h.pump(1);
    assert!(h
        .state()
        .error
        .as_deref()
        .unwrap()
        .starts_with("텍스트 영역 고치기 실패"));
    assert!(!fs::read_to_string(&a).unwrap().contains("hr-k2"));
    // 다른 문서의 토큰·잘못된 키는 받지 않는다.
    let stale = serde_json::json!({
        "token": h.token() + 1, "nodeText": node, "ordinal": 0, "start": 0, "end": 1, "key": "hr-k3",
    });
    assert!(h.text(actions::WRAP_TEXT, stale.to_string()).is_err());
    let bad = serde_json::json!({
        "token": h.token(), "nodeText": node, "ordinal": 0, "start": 0, "end": 1, "key": "a\"b",
    });
    assert!(h.text(actions::WRAP_TEXT, bad.to_string()).is_err());
}

#[test]
fn removing_the_last_comment_on_a_text_region_unwraps_it_in_the_html_file() {
    let mut h = Harness::new("unwrap", &[]);
    let a = h.root.join("a.html");
    let original = "<html><body><p>고칠 부분이 여기 있다.</p></body></html>";
    fs::write(&a, original).unwrap();
    h.text(actions::OPEN_FILE, a.display().to_string()).unwrap();
    h.pump(1);
    let body = serde_json::json!({
        "token": h.token(), "nodeText": "고칠 부분이 여기 있다.", "ordinal": 0, "start": 0, "end": 5,
        "key": "hr-k1",
    });
    h.text(actions::WRAP_TEXT, body.to_string()).unwrap();
    h.pump(1);
    h.pump(1);
    assert!(fs::read_to_string(&a).unwrap().contains("hr-k1"));

    // 같은 영역에 댓글 두 개: 하나를 지워도 영역은 남는다.
    sync(&mut h, vec![record("c1", "hr-k1"), record("c2", "hr-k1")]).unwrap();
    h.pump(1);
    let token = h.token();
    let delete = |id: &str| serde_json::json!({ "token": token, "id": id }).to_string();
    h.text(actions::DELETE_COMMENT, delete("c1")).unwrap();
    h.pump(1);
    assert!(fs::read_to_string(&a).unwrap().contains("hr-k1"));
    // 마지막 댓글을 지우면(사이드바) 원래 텍스트로 돌아간다. 저장과 풀기 결과가 함께 온다.
    h.text(actions::DELETE_COMMENT, delete("c2")).unwrap();
    h.pump(2);
    h.pump(1);
    assert_eq!(fs::read_to_string(&a).unwrap(), original);

    // 페이지에서 지운 경우(sync 로 빠짐)도 같다.
    let body = serde_json::json!({
        "token": h.token(), "nodeText": "고칠 부분이 여기 있다.", "ordinal": 0, "start": 0, "end": 2,
        "key": "hr-k2",
    });
    h.text(actions::WRAP_TEXT, body.to_string()).unwrap();
    h.pump(1);
    h.pump(1);
    sync(&mut h, vec![record("c3", "hr-k2"), record("c4", "card-A")]).unwrap();
    h.pump(1);
    sync(&mut h, vec![record("c4", "card-A")]).unwrap();
    h.pump(2);
    h.pump(1);
    assert_eq!(fs::read_to_string(&a).unwrap(), original);
}
