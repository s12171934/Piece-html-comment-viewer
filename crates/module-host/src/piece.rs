//! 보드(mac-module-shell 프로토타입)가 읽는 `piece.json` 형식과 검증.
//!
//! 정본: mac-module-shell `docs/module-contract.md` "피스 저장소 선언"·"사이드바와 피스 설정",
//! `prototype/Sources/PieceInstaller.swift`(`PieceManifest.isValid`), `PieceRelease.swift`(`PieceReleaseDownload.isValid`),
//! `PiecePresentation.swift`(`PieceToggle.isValid`, `PiecePresentation.isValid`),
//! `PieceVersion.swift`. 규칙을 그대로 옮겼다.
//!
//! 보드가 표현하는 피스 설정은 두 가지뿐이다.
//! - `presentation.sidebar {icon, visibleByDefault}`: 선언하면 보드 설정에 **사이드바에 표시** 스위치가
//!   생긴다. 스위치 값은 보드가 소유한다(모듈 데이터 폴더가 아니라 보드 자신의 저장소).
//! - `presentation.settings[] {key, title, defaultValue}`: 토글만. 값은 모듈 데이터 폴더의
//!   `settings/modules/<id>/<key>` 에 `true`/`false` 로 저장하고 모듈 설정 코드와 함께 쓴다.

use module_api::{ModuleDescriptor, SettingKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceManifest {
    pub schema_version: i64,
    pub id: String,
    pub title: String,
    pub entry_point: String,
    /// 세 숫자(`1.2.3`). 없으면 보드는 `0.0.0` 으로 본다.
    #[serde(default)]
    pub version: Option<String>,
    /// 모듈이 GitHub 릴리스로 배포한 실행 파일. 보드는 `v<version>` 태그 릴리스에서 받는다.
    #[serde(default)]
    pub runtime_release: Option<RuntimeRelease>,
    #[serde(default)]
    pub runtime_build: Option<RuntimeBuild>,
    #[serde(default)]
    pub presentation: Option<PiecePresentation>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeRelease {
    /// 릴리스 자산 이름(`PieceReleaseDownload.isValid`: 영숫자로 시작, `.dylib` 로 끝남).
    pub asset: String,
}

impl RuntimeRelease {
    pub fn is_valid(&self) -> bool {
        let Some(stem) = self.asset.strip_suffix(".dylib") else {
            return false;
        };
        let mut chars = stem.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
            && stem.len() <= 128
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeBuild {
    pub manifest_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PiecePresentation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<PieceSidebar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Vec<PieceToggle>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceSidebar {
    /// SF Symbols 이름. 없으면 보드는 `puzzlepiece` 를 쓴다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// 없으면 `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_by_default: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceToggle {
    pub key: String,
    pub title: String,
    pub default_value: bool,
}

/// 보드가 사이드바 아이콘이 없을 때 쓰는 기호.
pub const DEFAULT_SIDEBAR_ICON: &str = "puzzlepiece";

impl PieceToggle {
    /// `PieceToggle.isValid`: 키는 비지 않고 UTF-8 255바이트 이하, `.`·`..` 가 아니며
    /// `/ \ : NUL` 을 포함하지 않는다. 제목은 공백만이 아니어야 한다.
    pub fn validate(&self) -> Result<(), String> {
        let k = &self.key;
        if k.is_empty()
            || k.len() > 255
            || k == "."
            || k == ".."
            || k.contains(['/', '\\', ':', '\0'])
        {
            return Err(format!("허용하지 않는 설정 키 `{k}`"));
        }
        if self.title.trim().is_empty() {
            return Err(format!("설정 `{k}` 의 제목이 비어 있음"));
        }
        Ok(())
    }
}

impl PiecePresentation {
    pub fn toggles(&self) -> &[PieceToggle] {
        self.settings.as_deref().unwrap_or(&[])
    }

    /// 사이드바를 선언했으면 그 기본 표시 여부(없으면 `true`), 선언하지 않았으면 `None`
    /// (보드는 스위치도 항목도 만들지 않는다).
    pub fn sidebar_visible_by_default(&self) -> Option<bool> {
        self.sidebar
            .as_ref()
            .map(|s| s.visible_by_default.unwrap_or(true))
    }

    pub fn sidebar_icon(&self) -> &str {
        self.sidebar
            .as_ref()
            .and_then(|s| s.icon.as_deref())
            .unwrap_or(DEFAULT_SIDEBAR_ICON)
    }

    /// `PiecePresentation.isValid`: 토글마다 유효하고, 키가 대소문자를 무시해도 겹치지 않는다.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors: Vec<String> = self
            .toggles()
            .iter()
            .filter_map(|t| t.validate().err())
            .collect();
        let mut seen = HashSet::new();
        for t in self.toggles() {
            if !seen.insert(t.key.to_lowercase()) {
                errors.push(format!("설정 키 `{}` 중복(대소문자 무시)", t.key));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 모듈 선언에서 보드 형식을 만든다. 사이드바 항목(`menu_entry`)이 있으면 `sidebar` 를
    /// 선언하고, 설정은 모두 토글이어야 한다(보드는 토글만 표현한다).
    pub fn from_descriptor(descriptor: &ModuleDescriptor, icon: &str) -> Self {
        let settings = descriptor
            .settings
            .iter()
            .map(|s| {
                let SettingKind::Toggle { default } = s.kind;
                PieceToggle {
                    key: s.key.to_string(),
                    title: s.title.to_string(),
                    default_value: default,
                }
            })
            .collect();
        Self {
            sidebar: descriptor.menu_entry.as_ref().map(|_| PieceSidebar {
                icon: Some(icon.to_string()),
                visible_by_default: Some(true),
            }),
            settings: Some(settings),
        }
    }
}

/// `PieceVersion`: 세 부분, 각 부분은 숫자만이고 0 으로 시작하는 여러 자리가 아니다.
pub fn is_valid_version(v: &str) -> bool {
    let parts: Vec<_> = v.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && (p.len() == 1 || !p.starts_with('0'))
                && p.bytes().all(|b| b.is_ascii_digit())
        })
}

fn is_relative_file(path: &str) -> bool {
    !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}

fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    id.len() <= 128
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

impl PieceManifest {
    /// 해석과 검증. 보드는 형식이 틀린 선언을 설치하지 않는다.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let m: Self =
            serde_json::from_str(raw).map_err(|e| format!("piece.json 형식 오류: {e}"))?;
        m.validate().map_err(|e| e.join("; "))?;
        Ok(m)
    }

    /// `PieceManifest.isValid` 와 버전 해석 규칙. 오류를 모두 모아 돌려준다.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push(format!(
                "지원하지 않는 schemaVersion {}",
                self.schema_version
            ));
        }
        if !is_valid_id(&self.id) {
            errors.push(format!("id 형식 오류 `{}`", self.id));
        }
        if self.title.trim().is_empty() {
            errors.push("title 이 비어 있음".into());
        }
        if self.entry_point == "piece.json" || !is_relative_file(&self.entry_point) {
            errors.push(format!("entryPoint 경로 오류 `{}`", self.entry_point));
        }
        if let Some(v) = &self.version {
            if !is_valid_version(v) {
                errors.push(format!("version 형식 오류 `{v}`(예: 1.2.3)"));
            }
        }
        if let Some(r) = &self.runtime_release {
            if !r.is_valid() {
                errors.push(format!("runtimeRelease.asset 오류 `{}`", r.asset));
            }
            if self.version.is_none() {
                errors.push("runtimeRelease 는 version 이 필요함(릴리스 태그 v<version>)".into());
            }
        }
        if let Some(b) = &self.runtime_build {
            if !is_relative_file(&b.manifest_path)
                || b.manifest_path.rsplit('/').next() != Some("Cargo.toml")
            {
                errors.push(format!(
                    "runtimeBuild.manifestPath 오류 `{}`",
                    b.manifest_path
                ));
            }
        }
        if let Some(p) = &self.presentation {
            if let Err(e) = p.validate() {
                errors.extend(e);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// 보드가 설치에 쓸 실행 파일 선언이 있는지(릴리스·소스 빌드 중 하나 이상). 없으면 설치를 거절한다.
    pub fn declares_runtime(&self) -> bool {
        self.runtime_release.is_some() || self.runtime_build.is_some()
    }

    pub fn presentation(&self) -> PiecePresentation {
        self.presentation.clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toggle(key: &str, title: &str) -> PieceToggle {
        PieceToggle {
            key: key.into(),
            title: title.into(),
            default_value: false,
        }
    }

    fn manifest(extra: &str) -> String {
        format!(
            r#"{{"schemaVersion": 1, "id": "mac-html-review", "title": "HTML 리뷰",
               "entryPoint": "crates/a/src/lib.rs"{extra}}}"#
        )
    }

    #[test]
    fn toggle_rules_follow_the_board() {
        for bad in ["", ".", "..", "a/b", "a\\b", "a:b", "a\0b"] {
            assert!(toggle(bad, "제목").validate().is_err(), "{bad:?}");
        }
        assert!(toggle(&"k".repeat(256), "제목").validate().is_err());
        assert!(toggle(&"k".repeat(255), "제목").validate().is_ok());
        assert!(
            toggle("sidebar.visible", "제목").validate().is_ok(),
            "점은 허용"
        );
        assert!(toggle("key", " \n\t").validate().is_err(), "공백 제목");
    }

    #[test]
    fn duplicate_keys_ignore_case() {
        let p = PiecePresentation {
            sidebar: None,
            settings: Some(vec![toggle("showTree", "a"), toggle("SHOWTREE", "b")]),
        };
        assert!(p.validate().is_err());
    }

    #[test]
    fn sidebar_defaults() {
        let m = PieceManifest::parse(&manifest(r#", "presentation": {"sidebar": {}}"#)).unwrap();
        let p = m.presentation();
        assert_eq!(p.sidebar_visible_by_default(), Some(true));
        assert_eq!(p.sidebar_icon(), DEFAULT_SIDEBAR_ICON);
        assert!(p.toggles().is_empty());
        let none = PieceManifest::parse(&manifest("")).unwrap().presentation();
        assert_eq!(
            none.sidebar_visible_by_default(),
            None,
            "선언 없으면 스위치 없음"
        );
    }

    #[test]
    fn manifest_rules() {
        assert!(PieceManifest::parse(&manifest(r#", "version": "0.0.3""#)).is_ok());
        let release = PieceManifest::parse(&manifest(
            r#", "version": "0.0.3", "runtimeRelease": {"asset": "piece-runtime.dylib"}"#,
        ))
        .unwrap();
        assert!(release.declares_runtime());
        assert!(!PieceManifest::parse(&manifest(""))
            .unwrap()
            .declares_runtime());
        for bad in [
            r#", "version": "01.0.0""#,
            r#", "version": "1.0""#,
            r#", "runtimeBuild": {"manifestPath": "../x/Cargo.toml"}"#,
            r#", "runtimeBuild": {"manifestPath": "crates/x/Cargo.lock"}"#,
            r#", "version": "0.0.1", "runtimeRelease": {"asset": "piece.so"}"#,
            r#", "version": "0.0.1", "runtimeRelease": {"asset": "-x.dylib"}"#,
            r#", "version": "0.0.1", "runtimeRelease": {"asset": "a/b.dylib"}"#,
            r#", "runtimeRelease": {"asset": "piece-runtime.dylib"}"#,
            r#", "presentation": {"settings": [{"key": "a/b", "title": "t", "defaultValue": true}]}"#,
        ] {
            assert!(PieceManifest::parse(&manifest(bad)).is_err(), "{bad}");
        }
        let bad_id = r#"{"schemaVersion": 1, "id": "Mac", "title": "t", "entryPoint": "a"}"#;
        assert!(PieceManifest::parse(bad_id).is_err());
        let entry = r#"{"schemaVersion": 1, "id": "m", "title": "t", "entryPoint": "piece.json"}"#;
        assert!(PieceManifest::parse(entry).is_err());
        // 보드가 읽지 않는 필드(예: 이전 형식의 최상위 settings)는 무시된다.
        assert!(PieceManifest::parse(&manifest(r#", "settings": [{"kind": "text"}]"#)).is_ok());
    }
}
