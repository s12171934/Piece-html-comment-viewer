//! 셸 `shell-app` 쪽의 뷰 팩터리 경계. 계약 문서는 `ModuleViewFactory`(create·update)를 클래스
//! 그림으로만 정의하므로, 이 저장소에서는 AppKit 쪽 크레이트에 최소 트레이트로 둔다.
//! 셸 저장소에 정식 정의가 생기면 그것으로 바꾼다.

use module_api::{Command, ModuleId, SurfaceId, SurfaceKind, ViewState};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::NSView;
use std::{any::TypeId, rc::Rc};

/// 셸이 장착 시 발급하는 송신기. 뷰는 이것으로 `Command` 만 보낸다. 셸이 출처
/// (`Source::View(surface)`)와 장착 시점을 붙인다.
pub type CommandSender = Rc<dyn Fn(Command)>;

/// 표시 키 `(ModuleId, SurfaceId)` 하나의 뷰를 만든다.
pub trait ModuleViewFactory {
    fn module(&self) -> ModuleId;
    fn surface(&self) -> SurfaceId;
    fn kind(&self) -> SurfaceKind;
    /// `SurfaceSpec.state_type` 과 같아야 한다.
    fn state_type(&self) -> TypeId;
    fn create(&self, mtm: MainThreadMarker, sender: CommandSender) -> Box<dyn SurfaceView>;
}

/// 장착된 뷰.
pub trait SurfaceView {
    fn ns_view(&self) -> Retained<NSView>;
    /// 메인에서 빌린 불변 상태를 반영한다. 타입이 맞지 않으면 `Err`.
    fn update(&mut self, state: &ViewState) -> Result<(), String>;
}

/// 셸이 주는 폴더 선택기. 어댑터는 창이나 패널을 직접 만들지 않는다(디자인 시스템 "공용 컴포넌트와
/// 적용 경계"). 셸이 사용자 동작에 근거해 폴더 선택 패널을 비동기로 열고, 고른 경로를 콜백으로 준다
/// (취소하면 부르지 않는다). 어댑터는 그 경로를 뷰 송신기로 `set-folder` 명령에 실어 보낸다.
pub type FolderPicker = Rc<dyn Fn(Box<dyn FnOnce(std::path::PathBuf)>)>;
