//! mac-module-shell 의 `shell-core` 가 맡을 일 중 이 저장소의 하네스와 테스트에 필요한
//! 최소한만 구현한다: 등록 선언 검증, `modules/<ModuleId>/` 설정 범위, 활성화 ID 를 고정한
//! 결과 통로, 보드가 읽는 `piece.json`(`presentation`) 해석과 검증. AppKit 타입을 쓰지 않는다.

pub mod piece;
pub mod results;
pub mod settings;
pub mod validate;

pub use piece::{PieceManifest, PiecePresentation, PieceSidebar, PieceToggle};
pub use results::{HostResultSink, ResultQueue};
pub use settings::{validate_setting_key, FileSettings, MemorySettings};
pub use validate::{
    check_effect, check_view_command, check_view_factories, validate_descriptor, ViewFactorySpec,
};
