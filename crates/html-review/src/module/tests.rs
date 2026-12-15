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
