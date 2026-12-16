//! HTML 리뷰 모듈. 로컬 `.html` 의 DOM 요소에 단 댓글을 보관하고, 페이지가 보고한 앵커 상태로
//! "대상 요소 없음" 을 집계한다. 화면(WKWebView)은 `html-review-webview` 어댑터가 그린다.
//!
//! 이 크레이트는 `module-api` 계약만 쓰며 AppKit·WebKit 타입에 의존하지 않는다.

pub mod folder;
pub mod inline_wrap;
pub mod layout;
pub mod model;
pub mod module;
pub mod store;
mod time;
pub mod view;

pub use layout::{PaneFit, PaneLayout};
pub use model::{AnchorState, AnchorStatus, Annotation, Comment, CommentFile, DocumentMeta, Reply};
pub use module::{
    actions, open_file_command, set_folder_command, set_layout_command, settings_keys,
    HtmlReviewFactory, HtmlReviewModule, MODULE_ID, SIDEBAR_ICON, SURFACE_MAIN,
};
pub use store::{AppDataStore, CommentStore, SidecarStore, StoreKind};
pub use view::{
    list_rows, CommentFilter, CommentRow, DocumentOrder, DocumentView, FolderFile, FolderView,
    HtmlReviewViewState, PageRequest, PageRequestKind,
};
