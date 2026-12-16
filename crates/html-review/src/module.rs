//! `ModuleFactory` / `Module` 구현.

use crate::{
    folder::{self, FolderScan, Workspace},
    inline_wrap::{self, WrapSpec},
    layout::PaneLayout,
    model::{
        AnchorState, AnchorStatus, Comment, CommentFile, DocumentMeta, MarkerStatus, FILE_FORMAT,
    },
    store::{self, AppDataStore, CommentStore, SidecarStore},
    time::now_iso,
    view::{
        list_rows, CommentFilter, DocumentOrder, DocumentView, FolderFile, FolderView,
        HtmlReviewViewState, PageRequest, PageRequestKind,
    },
};
use module_api::*;
use serde::Deserialize;
use std::{
    any::TypeId,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    thread,
};

pub const MODULE_ID: ModuleId = ModuleId("mac-html-review");
pub const SURFACE_MAIN: SurfaceId = SurfaceId("main");
/// 보드 사이드바 항목의 아이콘(SF Symbols). `piece.json` 의 `presentation.sidebar.icon` 과 같아야 한다.
pub const SIDEBAR_ICON: &str = "doc.text.magnifyingglass";

/// 명령 ID. 모두 `main` 뷰에서 오는 `Invoke` 다.
pub mod actions {
    use module_api::ActionId;
    /// `Text`: 열 HTML 파일 경로.
    pub const OPEN_FILE: ActionId = ActionId("open-file");
    /// `Empty`: 열린 문서를 닫는다.
    pub const CLOSE_FILE: ActionId = ActionId("close-file");
    /// `Text`: `{"token", "records": [FeedbackRecord…]}` — 위젯 저장소의 전체 스냅샷.
    pub const SYNC_COMMENTS: ActionId = ActionId("sync-comments");
    /// `Text`: `{"token", "record": FeedbackRecord}` — 단건 생성·수정.
    pub const UPSERT_COMMENT: ActionId = ActionId("upsert-comment");
    /// `Text`: `{"token", "id"}` — 단건 삭제.
    pub const DELETE_COMMENT: ActionId = ActionId("delete-comment");
    /// `Text`: `{"token", "statuses": [{feedbackId, annotationIndex, placement}…]}` — 앵커 상태 보고.
    pub const REPORT_ANCHORS: ActionId = ActionId("report-anchors");
    /// `Text`: 댓글 ID, 빈 문자열이면 선택 해제.
    pub const SELECT_COMMENT: ActionId = ActionId("select-comment");
    /// `Empty`: 사이드바 "새 댓글". 주석 모드가 아니면 시작, 주석 모드면 취소를 요청한다.
    pub const TOGGLE_ANNOTATION: ActionId = ActionId("toggle-annotation");
    /// `Empty`: 사이드바 "핀 숨기기/표시". 페이지의 핀 표시를 뒤집는다.
    pub const TOGGLE_MARKERS: ActionId = ActionId("toggle-markers");
    /// `Text`: `{"token", "active": bool}` — 페이지의 주석 모드 시작·끝 보고.
    pub const REPORT_ANNOTATION: ActionId = ActionId("report-annotation");
    /// `Text`: `{"token", "id", "status": "open"|"resolved"}` — 사이드바의 해결·다시 열기.
    pub const SET_COMMENT_STATUS: ActionId = ActionId("set-comment-status");
    /// `Text`: `all` · `present` · `missing` — 목록 필터(세션 상태).
    pub const SET_COMMENT_FILTER: ActionId = ActionId("set-comment-filter");
    /// `Text`: 검색어(세션 상태). 빈 문자열이면 검색 해제.
    pub const SET_COMMENT_SEARCH: ActionId = ActionId("set-comment-search");
    /// `Text`: `{"token", "order": [{id, index}…]}` — 대상 요소의 문서 순서 보고.
    pub const REPORT_ORDER: ActionId = ActionId("report-order");
    /// `Empty`: 사이드바 DOM 트리 표시를 뒤집는다(설정 `showDomTree` 에 저장).
    pub const TOGGLE_DOM_TREE: ActionId = ActionId("toggle-dom-tree");
    /// `Text`: 작업 폴더 경로(셸이 폴더 선택 패널에서 받은 값). 빈 문자열이면 작업 폴더를 비운다.
    /// 기능 데이터 폴더의 `workspace.json` 에 기록해 다음 활성화에 복원한다.
    pub const SET_FOLDER: ActionId = ActionId("set-folder");
    /// `Empty`: 작업 폴더를 다시 훑는다(파일 추가·삭제·댓글 수 반영).
    pub const REFRESH_FOLDER: ActionId = ActionId("refresh-folder");
    /// `Text`: 화면 배치 JSON(`PaneLayout`, camelCase). 어댑터가 사이드바 너비를 끌어 바꾸거나 접고 펼 때,
    /// 기본 너비로 되돌릴 때, 목록/트리 경계를 옮길 때 보낸다. 범위를 벗어난 값은 고쳐서 받고,
    /// `workspace.json` 에 작업 폴더와 함께 기록한다.
    pub const SET_LAYOUT: ActionId = ActionId("set-layout");
    /// `Text`: `{"token", "nodeText", "ordinal", "start", "end", "key"}` — 페이지에서 드래그로 고른 텍스트를
    /// 원본 HTML 에서 `<span data-feedback-anchor="key">` 로 감싼다(`inline_wrap::WrapSpec`). 파일을 쓴다.
    pub const WRAP_TEXT: ActionId = ActionId("wrap-text");

    pub const ALL: [ActionId; 19] = [
        OPEN_FILE,
        CLOSE_FILE,
        SYNC_COMMENTS,
        UPSERT_COMMENT,
        DELETE_COMMENT,
        REPORT_ANCHORS,
        SELECT_COMMENT,
        TOGGLE_ANNOTATION,
        TOGGLE_MARKERS,
        REPORT_ANNOTATION,
        SET_COMMENT_STATUS,
        SET_COMMENT_FILTER,
        SET_COMMENT_SEARCH,
        REPORT_ORDER,
        TOGGLE_DOM_TREE,
        SET_FOLDER,
        REFRESH_FOLDER,
        SET_LAYOUT,
        WRAP_TEXT,
    ];
}

/// 설정 키(모두 Toggle).
pub mod settings_keys {
    /// 켜면 HTML 옆 sidecar, 끄면 앱 데이터 폴더에 저장한다. 문서를 열 때 읽는다.
    pub const STORE_BESIDE_FILE: &str = "storeBesideFile";
    pub const STORE_BESIDE_FILE_DEFAULT: bool = false;
    /// 목록에 "대상 요소 없음" 을 표시한다.
    pub const SHOW_MISSING_TARGETS: &str = "showMissingTargets";
    pub const SHOW_MISSING_TARGETS_DEFAULT: bool = true;
    /// 사이드바에 페이지 DOM 트리를 보인다.
    pub const SHOW_DOM_TREE: &str = "showDomTree";
    pub const SHOW_DOM_TREE_DEFAULT: bool = false;
}

// ---------------------------------------------------------------------------
// Factory
// ---------------------------------------------------------------------------

/// 팩터리. 셸이 이 모듈을 가져다 쓰는 진입점이다.
///
/// `data_root` 는 앱 데이터 저장소(`storeBesideFile = false` 일 때 댓글 파일)의 루트다. 셸이 정한
/// 이 모듈 전용 폴더를 넘긴다. 설정 범위 `modules/<ModuleId>/` 와 겹치면 안 된다(계약: 설정 범위에
/// 기능 데이터를 두지 않는다). 생성만으로는 파일·스레드를 만들지 않는다.
pub struct HtmlReviewFactory {
    data_root: PathBuf,
    /// 활성화가 바뀌어도 파일 I/O 순서를 지키는 차선. 정지한 인스턴스의 작업 스레드가 남은 저장을
    /// 끝낼 때까지 다음 인스턴스의 작업 스레드는 첫 작업을 시작하지 않는다(메인은 기다리지 않음).
    io_lane: Arc<Mutex<()>>,
}

impl HtmlReviewFactory {
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            data_root: data_root.into(),
            io_lane: Arc::default(),
        }
    }

    /// 셸 등록 목록에 바로 넣을 수 있는 트레이트 객체.
    pub fn boxed(data_root: impl Into<PathBuf>) -> Box<dyn ModuleFactory> {
        Box::new(Self::new(data_root))
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }
}

/// `set-folder` 명령을 만든다. 셸이 폴더 선택 패널에서 고른 경로를 뷰 송신기로 넘길 때 쓴다.
pub fn set_folder_command(path: &Path) -> Command {
    Command {
        action: actions::SET_FOLDER,
        payload: Payload::Text(path.display().to_string()),
    }
}

/// `set-layout` 명령을 만든다. 어댑터가 배치를 바꾼 뒤 뷰 송신기로 보낸다.
pub fn set_layout_command(layout: &crate::PaneLayout) -> Command {
    Command {
        action: actions::SET_LAYOUT,
        payload: Payload::Text(serde_json::to_string(layout).unwrap_or_default()),
    }
}

/// `open-file` 명령을 만든다. 셸이나 뷰 어댑터가 파일 선택 UI 에서 고른 경로를 넘길 때 쓴다.
/// 계약상 뷰 송신기로 보내야 한다(`views = [main]`, 고정 인자만 갖는 메뉴 연결로는 경로를 줄 수 없음).
pub fn open_file_command(path: &Path) -> Command {
    Command {
        action: actions::OPEN_FILE,
        payload: Payload::Text(path.display().to_string()),
    }
}

impl ModuleFactory for HtmlReviewFactory {
    fn descriptor(&self) -> ModuleDescriptor {
        let view_action = |id: ActionId, title: &'static str, input: PayloadKind| ActionSpec {
            id,
            title,
            trigger: Trigger::Invoke,
            input,
            needs: vec![],
            views: vec![SURFACE_MAIN],
        };
        ModuleDescriptor {
            id: MODULE_ID,
            title: "HTML 리뷰",
            menu_entry: Some(ModuleMenuSpec {
                surface: SURFACE_MAIN,
            }),
            settings: vec![
                SettingSpec {
                    key: settings_keys::STORE_BESIDE_FILE,
                    title: "댓글을 HTML 파일 옆에 저장(.comments.json)",
                    kind: SettingKind::Toggle {
                        default: settings_keys::STORE_BESIDE_FILE_DEFAULT,
                    },
                },
                SettingSpec {
                    key: settings_keys::SHOW_MISSING_TARGETS,
                    title: "댓글 목록에 대상 요소 없음 표시",
                    kind: SettingKind::Toggle {
                        default: settings_keys::SHOW_MISSING_TARGETS_DEFAULT,
                    },
                },
                SettingSpec {
                    key: settings_keys::SHOW_DOM_TREE,
                    title: "사이드바에 DOM 트리 표시",
                    kind: SettingKind::Toggle {
                        default: settings_keys::SHOW_DOM_TREE_DEFAULT,
                    },
                },
            ],
            actions: vec![
                view_action(actions::OPEN_FILE, "HTML 파일 열기", PayloadKind::Text),
                view_action(actions::CLOSE_FILE, "파일 닫기", PayloadKind::Empty),
                view_action(actions::SYNC_COMMENTS, "댓글 동기화", PayloadKind::Text),
                view_action(actions::UPSERT_COMMENT, "댓글 저장", PayloadKind::Text),
                view_action(actions::DELETE_COMMENT, "댓글 삭제", PayloadKind::Text),
                view_action(actions::REPORT_ANCHORS, "앵커 상태 보고", PayloadKind::Text),
                view_action(actions::SELECT_COMMENT, "댓글 선택", PayloadKind::Text),
                view_action(actions::TOGGLE_ANNOTATION, "새 댓글", PayloadKind::Empty),
                view_action(actions::TOGGLE_MARKERS, "핀 표시 전환", PayloadKind::Empty),
                view_action(
                    actions::REPORT_ANNOTATION,
                    "주석 모드 보고",
                    PayloadKind::Text,
                ),
                view_action(
                    actions::SET_COMMENT_STATUS,
                    "댓글 해결·다시 열기",
                    PayloadKind::Text,
                ),
                view_action(actions::SET_COMMENT_FILTER, "댓글 필터", PayloadKind::Text),
                view_action(actions::SET_COMMENT_SEARCH, "댓글 검색", PayloadKind::Text),
                view_action(actions::REPORT_ORDER, "문서 순서 보고", PayloadKind::Text),
                view_action(
                    actions::TOGGLE_DOM_TREE,
                    "DOM 트리 표시 전환",
                    PayloadKind::Empty,
                ),
                view_action(actions::SET_FOLDER, "작업 폴더 선택", PayloadKind::Text),
                view_action(
                    actions::REFRESH_FOLDER,
                    "작업 폴더 새로고침",
                    PayloadKind::Empty,
                ),
                view_action(actions::SET_LAYOUT, "화면 배치 기록", PayloadKind::Text),
                view_action(actions::WRAP_TEXT, "텍스트 영역 만들기", PayloadKind::Text),
            ],
            // 앱 메뉴 "파일 닫기". 사이드바 항목을 만들지 않는다(계약 "명령과 탐색").
            bindings: vec![Binding::Menu(Command {
                action: actions::CLOSE_FILE,
                payload: Payload::Empty,
            })],
            surfaces: vec![SurfaceSpec {
                id: SURFACE_MAIN,
                title: "HTML 리뷰",
                kind: SurfaceKind::Content,
                state_type: TypeId::of::<HtmlReviewViewState>(),
            }],
        }
    }

    fn create(&self) -> Result<Box<dyn Module>, ModuleError> {
        Ok(Box::new(HtmlReviewModule::with_lane(
            self.data_root.clone(),
            self.io_lane.clone(),
        )))
    }
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

enum Job {
    Load {
        request: RequestId,
        path: PathBuf,
        store: Arc<dyn CommentStore>,
    },
    Save {
        request: RequestId,
        path: PathBuf,
        store: Arc<dyn CommentStore>,
        file: Box<CommentFile>,
    },
    /// 마지막 작업 폴더 읽기. 기록이 없으면 결과를 보내지 않는다.
    LoadWorkspace {
        request: RequestId,
        data_root: PathBuf,
    },
    /// 작업 기록에 바뀐 항목만 합쳐 쓴다(파일의 나머지 항목은 그대로). 같은 작업 스레드라
    /// 시작 때의 읽기보다 늦게 돈다.
    SaveWorkspace {
        request: RequestId,
        data_root: PathBuf,
        folder: Option<Option<PathBuf>>,
        layout: Option<PaneLayout>,
    },
    Scan {
        request: RequestId,
        root: PathBuf,
        store: Arc<dyn CommentStore>,
    },
    /// 원본 HTML 의 텍스트 일부를 인라인 태그로 감싸 다시 쓴다.
    WrapText {
        request: RequestId,
        path: PathBuf,
        spec: WrapSpec,
    },
    /// 댓글이 모두 사라진 영역의 span 을 원본에서 푼다.
    UnwrapRegions {
        request: RequestId,
        path: PathBuf,
        keys: Vec<String>,
    },
}

/// `Job::WrapText` 의 결과: 바뀐 원본의 해시.
struct Wrapped {
    content_hash: String,
}

/// `Job::SaveWorkspace` 의 결과.
struct WorkspaceSaved;

/// 작업 스레드가 돌려주는 값(`WorkValue::Data`).
struct Loaded {
    path: PathBuf,
    content_hash: String,
    store: Arc<dyn CommentStore>,
    location: PathBuf,
    file: Option<CommentFile>,
}

struct Saved {
    #[allow(dead_code)]
    location: PathBuf,
}

/// 한 줄로 직렬화된 파일 I/O. 저장 순서가 뒤집히지 않게 스레드 하나만 쓴다.
struct IoWorker {
    tx: Option<mpsc::Sender<Job>>,
}

impl IoWorker {
    fn spawn(sink: Arc<dyn ResultSink>, lane: Arc<Mutex<()>>) -> Result<Self, ModuleError> {
        let (tx, rx) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("html-review-io".into())
            .spawn(move || {
                // 스레드가 사는 동안 차선을 잡는다. 이전 활성화의 스레드가 남은 저장을 끝내야
                // 이 스레드가 첫 작업(대개 같은 파일 읽기)을 시작한다.
                let _lane = lane.lock().unwrap_or_else(|e| e.into_inner());
                // 송신기가 닫혀도 남은 저장 작업은 끝낸다. 통로가 닫혔으면 결과만 버린다.
                for job in rx {
                    if let Some((request, outcome)) = run_job(job) {
                        let _ = sink.post(request, outcome);
                    }
                }
            })
            .map_err(|e| format!("작업 스레드 시작 실패: {e}"))?;
        Ok(Self { tx: Some(tx) })
    }

    fn send(&self, job: Job) -> Result<(), ModuleError> {
        self.tx
            .as_ref()
            .ok_or_else(|| "작업 스레드가 멈춤".to_string())?
            .send(job)
            .map_err(|_| "작업 스레드가 멈춤".to_string())
    }

    /// 송신기를 닫는다. 스레드 종료를 기다리지 않는다(메인 루프를 막지 않음).
    fn close(&mut self) {
        self.tx = None;
    }
}

/// 댓글들이 쓰는 영역 키(이 모듈이 텍스트 선택으로 만든 것만).
fn region_keys(comments: &[Comment]) -> Vec<String> {
    let mut keys: Vec<String> = comments
        .iter()
        .flat_map(|c| &c.annotations)
        .filter_map(|a| a.anchor_key.clone())
        .filter(|k| inline_wrap::is_region_key(k))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

/// 원본을 읽어 `edit` 로 바꾸고, 같은 폴더의 임시 파일에 쓴 뒤 바꿔 넣는다(권한은 원본을 따른다).
/// `edit` 가 `None` 이면 쓰지 않는다. 돌려주는 값은 지금 원본의 해시.
fn rewrite_file(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<Option<String>, String>,
) -> Result<String, String> {
    let source = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "{} 읽기 실패(UTF-8 이 아니면 고칠 수 없음): {e}",
            path.display()
        )
    })?;
    let Some(wrapped) = edit(&source)? else {
        return Ok(store::content_hash(source.as_bytes()));
    };
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} 파일 이름이 없음", path.display()))?;
    let tmp = path.with_file_name(format!(".{}.html-review-tmp", name.to_string_lossy()));
    std::fs::write(&tmp, &wrapped).map_err(|e| format!("{} 쓰기 실패: {e}", tmp.display()))?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} 바꿔 쓰기 실패: {e}", path.display())
    })?;
    Ok(store::content_hash(wrapped.as_bytes()))
}

fn run_job(job: Job) -> Option<(RequestId, WorkOutcome)> {
    let done = match job {
        Job::Load {
            request,
            path,
            store,
        } => {
            let result = (|| {
                let path = store::normalize(&path)
                    .map_err(|e| format!("{} 경로 오류: {e}", path.display()))?;
                let bytes = std::fs::read(&path)
                    .map_err(|e| format!("{} 열기 실패: {e}", path.display()))?;
                let file = store.load(&path)?;
                let location = store.location(&path);
                Ok(Loaded {
                    content_hash: store::content_hash(&bytes),
                    path,
                    store,
                    location,
                    file,
                })
            })();
            (request, result.map(|l| WorkValue::Data(Box::new(l))))
        }
        Job::Save {
            request,
            path,
            store,
            file,
        } => {
            let result = store.save(&path, &file).map(|location| Saved { location });
            (request, result.map(|s| WorkValue::Data(Box::new(s))))
        }
        Job::LoadWorkspace { request, data_root } => match folder::load_workspace(&data_root) {
            Ok(Some(w)) if w.folder.is_some() || w.layout.is_some() => {
                (request, Ok(WorkValue::Data(Box::new(w))))
            }
            // 기록이 없거나 비어 있으면 바꿀 상태가 없다.
            Ok(_) => return None,
            Err(e) => (request, Err(e)),
        },
        Job::SaveWorkspace {
            request,
            data_root,
            folder: new_folder,
            layout,
        } => {
            // 읽을 수 없는 기록은 새로 쓴다(작업 기록은 복원 편의일 뿐이다).
            let mut w = folder::load_workspace(&data_root)
                .ok()
                .flatten()
                .unwrap_or_default();
            if let Some(f) = new_folder {
                w.folder = f;
            }
            if layout.is_some() {
                w.layout = layout;
            }
            (
                request,
                folder::save_workspace(&data_root, &w)
                    .map(|_| WorkValue::Data(Box::new(WorkspaceSaved))),
            )
        }
        Job::Scan {
            request,
            root,
            store,
        } => (
            request,
            folder::scan(&root, &*store).map(|s| WorkValue::Data(Box::new(s))),
        ),
        Job::WrapText {
            request,
            path,
            spec,
        } => (
            request,
            rewrite_file(&path, |s| inline_wrap::wrap_text(s, &spec).map(Some))
                .map(|content_hash| WorkValue::Data(Box::new(Wrapped { content_hash }))),
        ),
        Job::UnwrapRegions {
            request,
            path,
            keys,
        } => (
            request,
            rewrite_file(&path, |s| {
                let (out, removed) = inline_wrap::unwrap_regions(s, &keys);
                Ok((!removed.is_empty()).then_some(out))
            })
            .map(|content_hash| WorkValue::Data(Box::new(Wrapped { content_hash }))),
        ),
    };
    Some(done)
}

// ---------------------------------------------------------------------------
// Module
// ---------------------------------------------------------------------------

struct OpenDocument {
    path: PathBuf,
    token: u64,
    content_hash: String,
    store: Arc<dyn CommentStore>,
    location: PathBuf,
    comments: Vec<Comment>,
}

pub struct HtmlReviewModule {
    data_root: PathBuf,
    io_lane: Arc<Mutex<()>>,
    settings: Option<Rc<dyn Settings>>,
    worker: Option<IoWorker>,
    /// `stop` 을 한 번이라도 불렀는지. 정지한 인스턴스는 다시 시작하지 않는다(재시작은 새 인스턴스).
    stopped: bool,
    next_request: u64,
    next_token: u64,
    pending_load: Option<RequestId>,
    pending_save: Option<RequestId>,
    document: Option<OpenDocument>,
    selected: Option<String>,
    error: Option<String>,
    /// 페이지가 보고한 주석 모드.
    annotating: bool,
    markers_visible: bool,
    next_page_request: u64,
    page_request: Option<PageRequest>,
    filter: CommentFilter,
    search: String,
    order: Vec<DocumentOrder>,
    records_sync: u64,
    /// 작업 폴더(고른 값, 스캔이 끝나면 정규화 경로).
    folder: Option<PathBuf>,
    folder_scan: Option<FolderScan>,
    folder_error: Option<String>,
    pending_workspace: Option<RequestId>,
    pending_workspace_save: Option<RequestId>,
    pending_scan: Option<RequestId>,
    /// 진행 중인 텍스트 감싸기(문서 토큰과 함께). 문서를 바꾸면 결과를 버린다.
    pending_source: Vec<(RequestId, u64)>,
    /// 화면 배치(사용자가 바꿨거나 기록에서 읽은 값).
    layout: Option<PaneLayout>,
    view: HtmlReviewViewState,
}

#[derive(Deserialize)]
struct Envelope<T> {
    token: u64,
    #[serde(flatten)]
    body: T,
}
#[derive(Deserialize)]
struct SyncBody {
    records: Vec<Comment>,
}
#[derive(Deserialize)]
struct UpsertBody {
    record: Comment,
}
#[derive(Deserialize)]
struct DeleteBody {
    id: String,
}
#[derive(Deserialize)]
struct StatusBody {
    id: String,
    status: String,
}
#[derive(Deserialize)]
struct OrderBody {
    order: Vec<DocumentOrder>,
}
#[derive(Deserialize)]
struct AnnotationBody {
    active: bool,
}
#[derive(Deserialize)]
struct ReportBody {
    statuses: Vec<MarkerStatus>,
}

impl HtmlReviewModule {
    /// 팩터리 밖에서 만든 인스턴스. 다른 인스턴스와 I/O 차선을 공유하지 않는다. 셸은
    /// `HtmlReviewFactory::create` 를 쓴다.
    pub fn new(data_root: PathBuf) -> Self {
        Self::with_lane(data_root, Arc::default())
    }

    fn with_lane(data_root: PathBuf, io_lane: Arc<Mutex<()>>) -> Self {
        Self {
            data_root,
            io_lane,
            settings: None,
            worker: None,
            stopped: false,
            next_request: 0,
            next_token: 0,
            pending_load: None,
            pending_save: None,
            document: None,
            selected: None,
            error: None,
            annotating: false,
            markers_visible: true,
            next_page_request: 0,
            page_request: None,
            filter: CommentFilter::All,
            search: String::new(),
            order: Vec::new(),
            records_sync: 0,
            folder: None,
            folder_scan: None,
            folder_error: None,
            pending_workspace: None,
            pending_workspace_save: None,
            pending_scan: None,
            pending_source: Vec::new(),
            layout: None,
            view: HtmlReviewViewState::default(),
        }
    }

    fn toggle(&self, key: &str, default: bool) -> bool {
        match self.settings.as_ref().map(|s| s.read(key)) {
            Some(Ok(Some(v))) => match v.as_str() {
                "true" => true,
                "false" => false,
                _ => default,
            },
            _ => default,
        }
    }

    fn new_request(&mut self) -> RequestId {
        self.next_request += 1;
        RequestId(self.next_request)
    }

    fn worker(&self) -> Result<&IoWorker, ModuleError> {
        self.worker
            .as_ref()
            .ok_or_else(|| "모듈이 시작되지 않음".to_string())
    }

    fn rebuild_view(&mut self) -> Vec<HostEffect> {
        let show_missing = self.toggle(
            settings_keys::SHOW_MISSING_TARGETS,
            settings_keys::SHOW_MISSING_TARGETS_DEFAULT,
        );
        let mut present_count = 0;
        let mut total_count = 0;
        let (document, comments, missing_count) = match &self.document {
            None => (None, Vec::new(), 0),
            Some(d) => {
                let rows = list_rows(
                    &d.comments,
                    &self.order,
                    self.filter,
                    &self.search,
                    show_missing,
                );
                let missing = d
                    .comments
                    .iter()
                    .filter(|c| c.anchor_status() == AnchorStatus::Missing)
                    .count();
                total_count = d.comments.len();
                present_count = d
                    .comments
                    .iter()
                    .filter(|c| {
                        matches!(
                            c.anchor_status(),
                            AnchorStatus::Present | AnchorStatus::Hidden
                        )
                    })
                    .count();
                let view = DocumentView {
                    path: d.path.clone(),
                    token: d.token,
                    content_hash: d.content_hash.clone(),
                    store_kind: d.store.kind(),
                    store_location: d.location.clone(),
                    records: d.comments.clone(),
                };
                (Some(view), rows, missing)
            }
        };
        let folder = self.folder.as_ref().map(|path| {
            let open = self.document.as_ref();
            let files = self
                .folder_scan
                .as_ref()
                .map(|scan| {
                    scan.entries
                        .iter()
                        .map(|e| {
                            let mut f = FolderFile {
                                path: e.path.clone(),
                                relative: e.relative.clone(),
                                comments: e.comments,
                                missing: e.missing,
                                open: false,
                                unreadable: e.unreadable,
                            };
                            // 열린 문서는 스캔 이후의 변경까지 반영한 지금 값을 보인다.
                            if let Some(d) = open.filter(|d| d.path == e.path) {
                                f.open = true;
                                f.comments = d.comments.len();
                                f.missing = d
                                    .comments
                                    .iter()
                                    .filter(|c| c.anchor_status() == AnchorStatus::Missing)
                                    .count();
                                f.unreadable = false;
                            }
                            f
                        })
                        .collect()
                })
                .unwrap_or_default();
            FolderView {
                path: path.clone(),
                files,
                scanning: self.pending_scan.is_some(),
                truncated: self.folder_scan.as_ref().is_some_and(|s| s.truncated),
                error: self.folder_error.clone(),
            }
        });
        self.view = HtmlReviewViewState {
            revision: self.view.revision + 1,
            loading: self.pending_load.is_some(),
            document,
            comments,
            missing_count,
            selected: self.selected.clone(),
            error: self.error.clone(),
            show_missing_targets: show_missing,
            annotating: self.annotating,
            markers_visible: self.markers_visible,
            page_request: self.page_request,
            total_count,
            present_count,
            filter: self.filter,
            search: self.search.clone(),
            show_dom_tree: self.toggle(
                settings_keys::SHOW_DOM_TREE,
                settings_keys::SHOW_DOM_TREE_DEFAULT,
            ),
            records_sync: self.records_sync,
            folder,
            layout: self.layout,
        };
        vec![HostEffect::Invalidate(SURFACE_MAIN)]
    }

    /// 열린 문서의 현재 댓글을 저장한다. 앞선 저장 요청은 대체된다.
    fn persist(&mut self) -> Result<(), ModuleError> {
        let request = self.new_request();
        let d = self.document.as_ref().ok_or("열린 문서가 없음")?;
        let file = CommentFile {
            format: FILE_FORMAT,
            document: DocumentMeta {
                path: d.path.display().to_string(),
                content_hash: d.content_hash.clone(),
                saved_at: now_iso(),
            },
            comments: d.comments.clone(),
        };
        let job = Job::Save {
            request,
            path: d.path.clone(),
            store: d.store.clone(),
            file: Box::new(file),
        };
        self.worker()?.send(job)?;
        self.pending_save = Some(request);
        Ok(())
    }

    fn text(payload: &Payload) -> Result<&str, ModuleError> {
        match payload {
            Payload::Text(t) => Ok(t),
            _ => Err("Text 인자가 필요함".to_string()),
        }
    }

    /// 열린 문서에 대한 명령의 본문을 해석하고 토큰을 확인한다.
    fn document_command<T: for<'de> Deserialize<'de>>(
        &self,
        payload: &Payload,
    ) -> Result<T, ModuleError> {
        let env: Envelope<T> = serde_json::from_str(Self::text(payload)?)
            .map_err(|e| format!("명령 인자 형식 오류: {e}"))?;
        match &self.document {
            Some(d) if d.token == env.token => Ok(env.body),
            Some(_) => Err("다른 문서에서 온 명령".to_string()),
            None => Err("열린 문서가 없음".to_string()),
        }
    }

    /// 열린 문서가 있으면 페이지 조작 요청을 새 번호로 남긴다.
    fn request_page(&mut self, kind: PageRequestKind) -> Result<bool, ModuleError> {
        if self.document.is_none() {
            return Err("열린 문서가 없음".to_string());
        }
        self.next_page_request += 1;
        self.page_request = Some(PageRequest {
            seq: self.next_page_request,
            kind,
        });
        Ok(true)
    }

    /// 문서를 새로 열거나 닫으면 페이지 상태(주석 모드·핀 표시·남은 요청)를 처음으로 돌린다.
    fn reset_page_state(&mut self) {
        self.order.clear();
        self.annotating = false;
        self.markers_visible = true;
        self.page_request = None;
    }

    fn doc_mut(&mut self) -> &mut OpenDocument {
        self.document.as_mut().expect("document_command 가 확인함")
    }

    /// 설정 `storeBesideFile` 에 맞는 저장소.
    fn current_store(&self) -> Arc<dyn CommentStore> {
        let beside = self.toggle(
            settings_keys::STORE_BESIDE_FILE,
            settings_keys::STORE_BESIDE_FILE_DEFAULT,
        );
        if beside {
            Arc::new(SidecarStore)
        } else {
            Arc::new(AppDataStore::new(self.data_root.clone()))
        }
    }

    /// 작업 폴더를 다시 훑는다. 앞선 스캔 요청은 대체된다(늦게 와도 버림).
    fn scan_folder(&mut self) -> Result<(), ModuleError> {
        let root = self.folder.clone().ok_or("작업 폴더가 없음")?;
        let request = self.new_request();
        let store = self.current_store();
        self.worker()?.send(Job::Scan {
            request,
            root,
            store,
        })?;
        self.pending_scan = Some(request);
        Ok(())
    }

    /// 작업 기록에 폴더나 배치를 작업 스레드에서 합쳐 쓴다. 앞선 쓰기 결과는 대체된다.
    fn save_workspace(
        &mut self,
        folder: Option<Option<PathBuf>>,
        layout: Option<PaneLayout>,
    ) -> Result<(), ModuleError> {
        let request = self.new_request();
        self.worker()?.send(Job::SaveWorkspace {
            request,
            data_root: self.data_root.clone(),
            folder,
            layout,
        })?;
        self.pending_workspace_save = Some(request);
        Ok(())
    }

    fn set_layout(&mut self, json: &str) -> Result<bool, ModuleError> {
        let layout: PaneLayout =
            serde_json::from_str(json).map_err(|e| format!("배치 형식 오류: {e}"))?;
        let layout = layout.clamped();
        if self.layout == Some(layout) {
            return Ok(false);
        }
        self.layout = Some(layout);
        self.save_workspace(None, Some(layout))?;
        Ok(true)
    }

    fn set_folder(&mut self, path: &str) -> Result<bool, ModuleError> {
        let path = path.trim();
        // 사용자가 고른 값이 시작 때 읽던 기록을 대체한다.
        self.pending_workspace = None;
        self.folder_scan = None;
        self.folder_error = None;
        self.pending_scan = None;
        self.folder = (!path.is_empty()).then(|| PathBuf::from(path));
        self.save_workspace(Some(self.folder.clone()), None)?;
        if self.folder.is_some() {
            self.scan_folder()?;
        }
        Ok(true)
    }

    fn open_file(&mut self, path: &str) -> Effects {
        let path = path.trim();
        if path.is_empty() {
            return Err("파일 경로가 비어 있음".to_string());
        }
        let store = self.current_store();
        let request = self.new_request();
        self.worker()?.send(Job::Load {
            request,
            path: PathBuf::from(path),
            store,
        })?;
        // 새 열기 요청이 이전 열기 요청을 대체한다.
        self.pending_load = Some(request);
        self.error = None;
        Ok(self.rebuild_view())
    }

    fn apply_reports(&mut self, statuses: &[MarkerStatus]) -> bool {
        let now = now_iso();
        let d = self.doc_mut();
        let mut changed = false;
        for c in &mut d.comments {
            let mine: Vec<&str> = statuses
                .iter()
                .filter(|s| s.feedback_id == c.id)
                .map(|s| s.placement.as_str())
                .collect();
            if mine.is_empty() {
                continue; // 이번 보고에 없는 댓글(다른 페이지 범위 등)은 그대로 둔다.
            }
            let status = AnchorStatus::aggregate(mine);
            if c.anchor_status() != status {
                c.anchor_state = Some(AnchorState {
                    status,
                    checked_at: now.clone(),
                });
                changed = true;
            }
        }
        changed
    }

    /// `before` 의 영역 키 가운데 지금 댓글이 하나도 쓰지 않는 것을 원본에서 푼다.
    fn release_regions(&mut self, before: Vec<String>) -> Result<(), ModuleError> {
        let d = self.document.as_ref().ok_or("열린 문서가 없음")?;
        let now = region_keys(&d.comments);
        let orphaned: Vec<String> = before.into_iter().filter(|k| !now.contains(k)).collect();
        if orphaned.is_empty() {
            return Ok(());
        }
        let (path, token) = (d.path.clone(), d.token);
        let request = self.new_request();
        self.worker()?.send(Job::UnwrapRegions {
            request,
            path,
            keys: orphaned,
        })?;
        self.pending_source.push((request, token));
        Ok(())
    }

    fn merge_records(&mut self, records: Vec<Comment>) {
        let d = self.doc_mut();
        let previous = std::mem::take(&mut d.comments);
        d.comments = records
            .into_iter()
            .map(|mut r| {
                if r.anchor_state.is_none() {
                    r.anchor_state = previous
                        .iter()
                        .find(|p| p.id == r.id)
                        .and_then(|p| p.anchor_state.clone());
                }
                r
            })
            .collect();
    }
}

impl Module for HtmlReviewModule {
    fn start(&mut self, cx: ModuleContext) -> Effects {
        if self.stopped {
            return Err("정지한 인스턴스는 다시 시작하지 않음(새 인스턴스를 만들 것)".to_string());
        }
        if self.worker.is_some() {
            return Err("이미 시작됨".to_string());
        }
        self.settings = Some(cx.settings);
        self.worker = Some(IoWorker::spawn(cx.results, self.io_lane.clone())?);
        // 마지막 작업 폴더를 작업 스레드에서 읽는다(기록이 없으면 결과가 오지 않는다).
        let request = self.new_request();
        self.worker()?.send(Job::LoadWorkspace {
            request,
            data_root: self.data_root.clone(),
        })?;
        self.pending_workspace = Some(request);
        Ok(self.rebuild_view())
    }

    fn handle_action(&mut self, event: ActionEvent) -> Effects {
        self.worker()?;
        if !matches!(event.phase, Phase::Invoke) {
            return Err("Invoke 만 받음".to_string());
        }
        let Command { action, payload } = &event.command;
        let result = if *action == actions::OPEN_FILE {
            return self.open_file(Self::text(payload)?);
        } else if *action == actions::CLOSE_FILE {
            self.document = None;
            self.pending_load = None;
            self.pending_save = None;
            self.selected = None;
            self.error = None;
            self.reset_page_state();
            Ok(true)
        } else if *action == actions::TOGGLE_ANNOTATION {
            // 상태는 페이지 보고(`report-annotation`)로만 바뀐다. 여기서는 요청만 남긴다.
            let kind = if self.annotating {
                PageRequestKind::CancelAnnotation
            } else {
                PageRequestKind::StartAnnotation
            };
            self.request_page(kind)
        } else if *action == actions::TOGGLE_MARKERS {
            if self.document.is_none() {
                return Err("열린 문서가 없음".to_string());
            }
            self.markers_visible = !self.markers_visible;
            Ok(true)
        } else if *action == actions::SET_COMMENT_STATUS {
            let body: StatusBody = self.document_command(payload)?;
            if !matches!(body.status.as_str(), "open" | "resolved") {
                return Err(format!("알 수 없는 상태 `{}`", body.status));
            }
            let now = now_iso();
            let d = self.doc_mut();
            let c = d
                .comments
                .iter_mut()
                .find(|c| c.id == body.id)
                .ok_or_else(|| format!("댓글 `{}` 이 없음", body.id))?;
            c.resolved_at = (body.status == "resolved").then(|| now.clone());
            c.status = body.status;
            c.updated_at = now;
            self.records_sync += 1;
            self.persist().map(|_| true)
        } else if *action == actions::SET_COMMENT_FILTER {
            let text = Self::text(payload)?;
            self.filter = CommentFilter::parse(text)
                .ok_or_else(|| format!("알 수 없는 필터 `{}`", text.trim()))?;
            Ok(true)
        } else if *action == actions::SET_COMMENT_SEARCH {
            let text = Self::text(payload)?.trim().to_string();
            if text == self.search {
                Ok(false)
            } else {
                self.search = text;
                Ok(true)
            }
        } else if *action == actions::REPORT_ORDER {
            let body: OrderBody = self.document_command(payload)?;
            if body.order == self.order {
                Ok(false)
            } else {
                self.order = body.order;
                Ok(true)
            }
        } else if *action == actions::TOGGLE_DOM_TREE {
            let shown = self.toggle(
                settings_keys::SHOW_DOM_TREE,
                settings_keys::SHOW_DOM_TREE_DEFAULT,
            );
            let settings = self.settings.as_ref().ok_or("모듈이 시작되지 않음")?;
            settings.write(
                settings_keys::SHOW_DOM_TREE,
                if shown { "false" } else { "true" },
            )?;
            Ok(true)
        } else if *action == actions::SET_FOLDER {
            self.set_folder(Self::text(payload)?)
        } else if *action == actions::SET_LAYOUT {
            self.set_layout(Self::text(payload)?)
        } else if *action == actions::REFRESH_FOLDER {
            self.scan_folder().map(|_| true)
        } else if *action == actions::REPORT_ANNOTATION {
            let body: AnnotationBody = self.document_command(payload)?;
            if self.annotating == body.active {
                Ok(false)
            } else {
                self.annotating = body.active;
                Ok(true)
            }
        } else if *action == actions::SYNC_COMMENTS {
            let body: SyncBody = self.document_command(payload)?;
            let before = region_keys(&self.doc_mut().comments);
            self.merge_records(body.records);
            self.release_regions(before)?;
            self.persist().map(|_| true)
        } else if *action == actions::UPSERT_COMMENT {
            let body: UpsertBody = self.document_command(payload)?;
            let d = self.doc_mut();
            let mut record = body.record;
            match d.comments.iter_mut().find(|c| c.id == record.id) {
                Some(existing) => {
                    if record.anchor_state.is_none() {
                        record.anchor_state = existing.anchor_state.take();
                    }
                    *existing = record;
                }
                None => d.comments.insert(0, record),
            }
            self.persist().map(|_| true)
        } else if *action == actions::DELETE_COMMENT {
            let body: DeleteBody = self.document_command(payload)?;
            let regions = region_keys(&self.doc_mut().comments);
            let d = self.doc_mut();
            let before = d.comments.len();
            d.comments.retain(|c| c.id != body.id);
            if d.comments.len() == before {
                return Err(format!("댓글 `{}` 이 없음", body.id));
            }
            if self.selected.as_deref() == Some(body.id.as_str()) {
                self.selected = None;
            }
            self.release_regions(regions)?;
            // 사이드바에서 지웠으면 페이지 저장소에도 반영한다(페이지에서 지운 경우 다시 넣어도 같다).
            self.records_sync += 1;
            self.persist().map(|_| true)
        } else if *action == actions::REPORT_ANCHORS {
            let body: ReportBody = self.document_command(payload)?;
            if self.apply_reports(&body.statuses) {
                self.persist().map(|_| true)
            } else {
                Ok(false)
            }
        } else if *action == actions::WRAP_TEXT {
            let spec: WrapSpec = self.document_command(payload)?;
            if !inline_wrap::valid_key(&spec.key) {
                return Err(format!("영역 키 `{}` 를 쓸 수 없음", spec.key));
            }
            let d = self.document.as_ref().expect("document_command 가 확인함");
            let (path, token) = (d.path.clone(), d.token);
            let request = self.new_request();
            self.worker()?.send(Job::WrapText {
                request,
                path,
                spec,
            })?;
            self.pending_source.push((request, token));
            Ok(false)
        } else if *action == actions::SELECT_COMMENT {
            let id = Self::text(payload)?.trim();
            self.selected = (!id.is_empty()).then(|| id.to_string());
            Ok(true)
        } else {
            Err(format!("알 수 없는 명령 `{}`", action.0))
        };
        match result {
            Ok(true) => Ok(self.rebuild_view()),
            Ok(false) => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    fn handle_result(&mut self, result: WorkResult) -> Effects {
        let request = Some(result.request);
        if request == self.pending_load {
            self.pending_load = None;
            match result.outcome {
                Ok(WorkValue::Data(data)) => match data.downcast::<Loaded>() {
                    Ok(l) => {
                        let l = *l;
                        self.next_token += 1;
                        self.reset_page_state();
                        self.selected = None;
                        self.error = None;
                        self.pending_save = None;
                        self.document = Some(OpenDocument {
                            path: l.path,
                            token: self.next_token,
                            content_hash: l.content_hash,
                            store: l.store,
                            location: l.location,
                            comments: l.file.map(|f| f.comments).unwrap_or_default(),
                        });
                        // 파일을 바꿀 때 작업 폴더를 다시 훑어 새 파일과 직전 문서의 댓글 수를
                        // 반영한다(같은 작업 스레드라 앞선 저장이 끝난 뒤 읽는다).
                        if self.folder.is_some() {
                            if let Err(e) = self.scan_folder() {
                                self.folder_error = Some(e);
                            }
                        }
                    }
                    Err(_) => self.error = Some("열기 결과 타입이 맞지 않음".to_string()),
                },
                Ok(_) => self.error = Some("열기 결과 종류가 맞지 않음".to_string()),
                Err(e) => self.error = Some(e),
            }
            Ok(self.rebuild_view())
        } else if request == self.pending_save {
            self.pending_save = None;
            match result.outcome {
                Ok(WorkValue::Data(data)) if data.is::<Saved>() => {
                    // 저장 성공이 이전 저장 오류를 지운다.
                    if self
                        .error
                        .as_deref()
                        .is_some_and(|e| e.starts_with("저장 실패"))
                    {
                        self.error = None;
                        return Ok(self.rebuild_view());
                    }
                    Ok(vec![])
                }
                Ok(_) => {
                    self.error = Some("저장 실패: 결과 타입이 맞지 않음".to_string());
                    Ok(self.rebuild_view())
                }
                Err(e) => {
                    self.error = Some(format!("저장 실패: {e}"));
                    Ok(self.rebuild_view())
                }
            }
        } else if request == self.pending_workspace {
            self.pending_workspace = None;
            match result.outcome {
                Ok(WorkValue::Data(data)) => match data.downcast::<Workspace>() {
                    Ok(w) => {
                        self.folder = w.folder;
                        // 읽는 사이에 사용자가 바꾼 배치가 이긴다.
                        if self.layout.is_none() {
                            self.layout = w.layout.map(PaneLayout::clamped);
                        }
                        if self.folder.is_some() {
                            self.scan_folder()?;
                        }
                    }
                    Err(_) => self.folder_error = Some("작업 폴더 기록 타입이 맞지 않음".into()),
                },
                Ok(_) => self.folder_error = Some("작업 폴더 기록 종류가 맞지 않음".into()),
                Err(e) => self.folder_error = Some(format!("작업 폴더 복원 실패: {e}")),
            }
            Ok(self.rebuild_view())
        } else if request == self.pending_workspace_save {
            self.pending_workspace_save = None;
            match result.outcome {
                Ok(WorkValue::Data(data)) if data.is::<WorkspaceSaved>() => Ok(vec![]),
                Ok(_) => {
                    self.folder_error = Some("작업 폴더 기록 실패: 결과 타입이 맞지 않음".into());
                    Ok(self.rebuild_view())
                }
                Err(e) => {
                    self.folder_error = Some(format!("작업 폴더 기록 실패: {e}"));
                    Ok(self.rebuild_view())
                }
            }
        } else if request == self.pending_scan {
            self.pending_scan = None;
            match result.outcome {
                Ok(WorkValue::Data(data)) => match data.downcast::<FolderScan>() {
                    Ok(scan) => {
                        self.folder = Some(scan.root.clone());
                        self.folder_scan = Some(*scan);
                        self.folder_error = None;
                    }
                    Err(_) => self.folder_error = Some("스캔 결과 타입이 맞지 않음".into()),
                },
                Ok(_) => self.folder_error = Some("스캔 결과 종류가 맞지 않음".into()),
                Err(e) => {
                    // 이전 목록은 남기지 않는다(없는 폴더의 파일을 열지 않게).
                    self.folder_scan = None;
                    self.folder_error = Some(e);
                }
            }
            Ok(self.rebuild_view())
        } else if let Some(i) = self
            .pending_source
            .iter()
            .position(|(r, _)| *r == result.request)
        {
            let (_, token) = self.pending_source.remove(i);
            let Some(d) = self.document.as_mut().filter(|d| d.token == token) else {
                return Ok(vec![]); // 그사이 다른 문서를 열었다.
            };
            match result.outcome {
                Ok(WorkValue::Data(data)) => match data.downcast::<Wrapped>() {
                    Ok(w) => {
                        d.content_hash = w.content_hash;
                        // 저장된 댓글 파일의 문서 해시도 새 원본에 맞춘다.
                        self.persist()?;
                        Ok(vec![])
                    }
                    Err(_) => {
                        self.error = Some("텍스트 영역 고치기 실패: 결과 타입이 맞지 않음".into());
                        Ok(self.rebuild_view())
                    }
                },
                Ok(_) => {
                    self.error = Some("텍스트 영역 고치기 실패: 결과 종류가 맞지 않음".into());
                    Ok(self.rebuild_view())
                }
                Err(e) => {
                    self.error = Some(format!("텍스트 영역 고치기 실패: {e}"));
                    Ok(self.rebuild_view())
                }
            }
        } else {
            // 대체됐거나 이미 소비한 요청: 상태를 바꾸지 않는다.
            Ok(vec![])
        }
    }

    fn view_state(&self, surface: SurfaceId) -> Result<&ViewState, ModuleError> {
        if surface == SURFACE_MAIN {
            Ok(&self.view)
        } else {
            Err(format!("표면 `{}` 이 없음", surface.0))
        }
    }

    fn stop(&mut self) -> Result<(), ModuleError> {
        self.stopped = true;
        if let Some(mut w) = self.worker.take() {
            w.close();
        }
        self.pending_load = None;
        self.pending_save = None;
        self.pending_workspace = None;
        self.pending_workspace_save = None;
        self.pending_scan = None;
        self.pending_source.clear();
        Ok(())
    }
}

/// 문서 경로가 같은지(정규화 후) 비교한다. 테스트와 어댑터에서 쓴다.
pub fn same_document(a: &Path, b: &Path) -> bool {
    match (store::normalize(a), store::normalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
