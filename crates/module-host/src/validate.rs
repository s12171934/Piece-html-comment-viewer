//! module-contract.md "등록 정보와 검증" 1~6 항을 검사한다.

use module_api::{
    ActionId, Binding, Command, ModuleDescriptor, Payload, PayloadKind, Shortcut, SurfaceId,
    SurfaceKind, Trigger,
};
use std::collections::HashSet;

/// 선언이 계약 규칙을 모두 만족하면 `Ok`, 아니면 위반 사유 목록을 돌려준다.
pub fn validate_descriptor(d: &ModuleDescriptor) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();

    // 1. 식별자
    if d.id.0.trim().is_empty() {
        errors.push("빈 모듈 ID".to_string());
    } else if !is_slug(d.id.0) {
        errors.push(format!(
            "모듈 ID `{}` 는 소문자·숫자·하이픈 슬러그가 아님",
            d.id.0
        ));
    }
    if d.title.trim().is_empty() {
        errors.push("빈 표시명".to_string());
    }
    let mut action_ids = HashSet::new();
    for a in &d.actions {
        if a.id.0.is_empty() {
            errors.push("빈 명령 ID".to_string());
        }
        if !action_ids.insert(a.id.0) {
            errors.push(format!("중복 명령 ID `{}`", a.id.0));
        }
    }
    let mut surface_ids = HashSet::new();
    for s in &d.surfaces {
        if s.id.0.is_empty() {
            errors.push("빈 표면 ID".to_string());
        }
        if !surface_ids.insert(s.id.0) {
            errors.push(format!("중복 표면 ID `{}`", s.id.0));
        }
    }

    // 2. 참조 — views 와 창 단축키는 선언한 표면만 가리킨다.
    let surface_exists = |id: &SurfaceId| d.surfaces.iter().any(|s| s.id == *id);
    for a in &d.actions {
        for v in &a.views {
            if !surface_exists(v) {
                errors.push(format!(
                    "명령 `{}` 의 views 가 없는 표면 `{}` 를 가리킴",
                    a.id.0, v.0
                ));
            }
        }
        // 3. 뷰는 Invoke 만 쓴다.
        if !a.views.is_empty() && !matches!(a.trigger, Trigger::Invoke) {
            errors.push(format!("뷰 명령 `{}` 은 Invoke 여야 함", a.id.0));
        }
        if let PayloadKind::Choice(options) = a.input {
            if options.is_empty() {
                errors.push(format!("명령 `{}` 의 Choice 후보가 비어 있음", a.id.0));
            }
        }
        if matches!(a.trigger, Trigger::PressRelease) && !matches!(a.input, PayloadKind::Empty) {
            errors.push(format!(
                "PressRelease 명령 `{}` 은 인자가 없어야 함",
                a.id.0
            ));
        }
    }
    let mut shortcuts = HashSet::new();
    for b in &d.bindings {
        let (command, shortcut, window_surface, global) = match b {
            Binding::Menu(c) | Binding::Toolbar(c) => (c, None, None, false),
            Binding::Window(s, k, c) => (c, Some(k), Some(s), false),
            Binding::Global(k, c) => (c, Some(k), None, true),
        };
        if let Some(s) = window_surface {
            if !surface_exists(s) {
                errors.push(format!("창 단축키가 없는 표면 `{}` 를 가리킴", s.0));
            }
        }
        match d.actions.iter().find(|a| a.id == command.action) {
            None => errors.push(format!("연결이 없는 명령 `{}` 을 가리킴", command.action.0)),
            Some(a) => {
                if !global && !matches!(a.trigger, Trigger::Invoke) {
                    errors.push(format!("메뉴·툴바·창 연결 `{}` 은 Invoke 여야 함", a.id.0));
                }
                if let Err(e) = check_payload(&a.input, &command.payload) {
                    errors.push(format!("연결 `{}` 의 고정 인자: {e}", a.id.0));
                }
            }
        }
        // 4. 조합
        if let Some(k) = shortcut {
            match normalize_shortcut(k) {
                Err(e) => errors.push(e),
                Ok(key) => {
                    if !shortcuts.insert(key.clone()) {
                        errors.push(format!("중복 기본 연결 `{key}`"));
                    }
                }
            }
        }
    }

    // 5. 사이드바
    if let Some(menu) = &d.menu_entry {
        match d.surfaces.iter().find(|s| s.id == menu.surface) {
            None => errors.push(format!(
                "menu_entry 가 없는 표면 `{}` 를 가리킴",
                menu.surface.0
            )),
            Some(s) if matches!(s.kind, SurfaceKind::Panel) => {
                errors.push(format!("menu_entry 가 Panel 표면 `{}` 을 가리킴", s.id.0))
            }
            Some(_) => {}
        }
    }

    // 6. 설정 행
    let mut keys = HashSet::new();
    for s in &d.settings {
        if let Err(e) = crate::settings::validate_setting_key(s.key) {
            errors.push(e);
        }
        if s.title.trim().is_empty() {
            errors.push(format!("설정 `{}` 의 표시명이 비어 있음", s.key));
        }
        if !keys.insert(s.key) {
            errors.push(format!("중복 설정 키 `{}`", s.key));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// 전달 때 모든 인자를 검사하는 규칙(3항)을 셸이 쓰도록 공개한다.
pub fn check_payload(kind: &PayloadKind, payload: &Payload) -> Result<(), String> {
    match (kind, payload) {
        (PayloadKind::Empty, Payload::Empty) | (PayloadKind::Text, Payload::Text(_)) => Ok(()),
        (PayloadKind::Choice(options), Payload::Choice(v)) if options.contains(v) => Ok(()),
        (PayloadKind::Choice(_), Payload::Choice(v)) => Err(format!("선언하지 않은 후보 `{v}`")),
        _ => Err("인자 형식이 선언과 다름".to_string()),
    }
}

/// 뷰에서 온 명령을 셸이 검사하는 규칙(명령 전달 2·3항): 선언한 명령이고, 발신 표면이 `views`
/// 에 있고, `Invoke` 이며 인자가 맞아야 한다.
pub fn check_view_command(
    d: &ModuleDescriptor,
    surface: SurfaceId,
    command: &Command,
) -> Result<(), String> {
    let action = find_action(d, command.action)
        .ok_or_else(|| format!("선언하지 않은 명령 `{}`", command.action.0))?;
    if !action.views.contains(&surface) {
        return Err(format!(
            "표면 `{}` 은 명령 `{}` 을 보낼 수 없음",
            surface.0, action.id.0
        ));
    }
    if !matches!(action.trigger, Trigger::Invoke) {
        return Err(format!("뷰 명령 `{}` 은 Invoke 여야 함", action.id.0));
    }
    check_payload(&action.input, &command.payload)
}

fn find_action(d: &ModuleDescriptor, id: ActionId) -> Option<&module_api::ActionSpec> {
    d.actions.iter().find(|a| a.id == id)
}

fn is_slug(s: &str) -> bool {
    !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn normalize_shortcut(k: &Shortcut) -> Result<String, String> {
    use module_api::Modifier;
    let key = k.key.trim().to_lowercase();
    let known = key.chars().count() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric())
        || matches!(
            key.as_str(),
            "space" | "return" | "tab" | "escape" | "delete" | "left" | "right" | "up" | "down"
        );
    if !known {
        return Err(format!("알 수 없는 키 `{}`", k.key));
    }
    let mut mods = [false; 4];
    for m in &k.modifiers {
        let i = match m {
            Modifier::Control => 0,
            Modifier::Option => 1,
            Modifier::Command => 2,
            Modifier::Shift => 3,
        };
        if mods[i] {
            return Err(format!("`{}` 조합에 중복 보조키", k.key));
        }
        mods[i] = true;
    }
    if !(mods[0] || mods[1] || mods[2]) {
        return Err(format!(
            "`{}` 단축키에 Control·Option·Command 가 없음",
            k.key
        ));
    }
    let names = ["ctrl", "opt", "cmd", "shift"];
    let prefix: Vec<&str> = (0..4).filter(|i| mods[*i]).map(|i| names[i]).collect();
    Ok(format!("{}+{key}", prefix.join("+")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use module_api::*;
    use std::any::TypeId;

    fn base() -> ModuleDescriptor {
        ModuleDescriptor {
            id: ModuleId("sample"),
            title: "샘플",
            menu_entry: Some(ModuleMenuSpec {
                surface: SurfaceId("main"),
            }),
            settings: vec![SettingSpec {
                key: "flag",
                title: "플래그",
                kind: SettingKind::Toggle { default: true },
            }],
            actions: vec![ActionSpec {
                id: ActionId("go"),
                title: "이동",
                trigger: Trigger::Invoke,
                input: PayloadKind::Empty,
                needs: vec![],
                views: vec![SurfaceId("main")],
            }],
            bindings: vec![Binding::Menu(Command {
                action: ActionId("go"),
                payload: Payload::Empty,
            })],
            surfaces: vec![SurfaceSpec {
                id: SurfaceId("main"),
                title: "본문",
                kind: SurfaceKind::Content,
                state_type: TypeId::of::<()>(),
            }],
        }
    }

    #[test]
    fn valid_descriptor_passes() {
        assert!(validate_descriptor(&base()).is_ok());
    }

    #[test]
    fn rejects_each_rule_violation() {
        let mut d = base();
        d.id = ModuleId("");
        assert!(validate_descriptor(&d).is_err());

        let mut d = base();
        d.settings.push(SettingSpec {
            key: "flag",
            title: "중복",
            kind: SettingKind::Toggle { default: false },
        });
        assert!(validate_descriptor(&d).is_err());

        for bad in ["", "a/b", ".", ".."] {
            let mut d = base();
            d.settings[0].key = bad;
            assert!(validate_descriptor(&d).is_err(), "{bad}");
        }

        let mut d = base();
        d.bindings = vec![Binding::Menu(Command {
            action: ActionId("missing"),
            payload: Payload::Empty,
        })];
        assert!(validate_descriptor(&d).is_err());

        let mut d = base();
        d.surfaces[0].kind = SurfaceKind::Panel;
        assert!(validate_descriptor(&d).is_err());

        let mut d = base();
        d.actions[0].views = vec![SurfaceId("nope")];
        assert!(validate_descriptor(&d).is_err());

        let mut d = base();
        d.bindings = vec![Binding::Window(
            SurfaceId("main"),
            Shortcut {
                key: "1",
                modifiers: vec![],
            },
            Command {
                action: ActionId("go"),
                payload: Payload::Empty,
            },
        )];
        assert!(validate_descriptor(&d).is_err());

        let mut d = base();
        d.bindings = vec![Binding::Menu(Command {
            action: ActionId("go"),
            payload: Payload::Text("x".into()),
        })];
        assert!(validate_descriptor(&d).is_err());
    }

    #[test]
    fn view_command_must_come_from_declared_surface() {
        let d = base();
        let cmd = Command {
            action: ActionId("go"),
            payload: Payload::Empty,
        };
        assert!(check_view_command(&d, SurfaceId("main"), &cmd).is_ok());
        assert!(check_view_command(&d, SurfaceId("other"), &cmd).is_err());
        let bad = Command {
            action: ActionId("go"),
            payload: Payload::Text(String::new()),
        };
        assert!(check_view_command(&d, SurfaceId("main"), &bad).is_err());
    }
}
