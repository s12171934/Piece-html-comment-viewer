//! 작업 폴더: 폴더 안 HTML 파일 목록과 파일별 댓글 수, 마지막으로 고른 폴더의 기록.
//!
//! 모두 작업 스레드에서 호출된다(메인을 막지 않는다).
//!
//! - 스캔은 하위 폴더를 포함한다. 숨김 항목(`.` 으로 시작)·`node_modules`·심볼릭 링크 폴더는 건너뛴다
//!   (링크 순환 방지). 깊이 [`MAX_DEPTH`], 파일 [`MAX_FILES`] 개까지 본다.
//! - 마지막 폴더는 설정 범위가 아니라 기능 데이터 폴더(`<data_root>/workspace.json`)에 둔다. 계약상
//!   설정 범위 `modules/<ModuleId>/` 에는 기능 데이터를 두지 않는다.

use crate::{
    model::AnchorStatus,
    store::{self, CommentStore},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const MAX_DEPTH: usize = 12;
pub const MAX_FILES: usize = 2000;
const SKIP_DIRS: [&str; 1] = ["node_modules"];

/// 폴더 안 HTML 파일 하나.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderEntry {
    /// 정규화한 절대 경로(문서를 열 때의 키와 같다).
    pub path: PathBuf,
    /// 폴더 기준 상대 경로(`/` 구분).
    pub relative: String,
    pub comments: usize,
    pub missing: usize,
    /// 저장 파일을 읽지 못함(형식 오류 등). 개수는 0 으로 둔다.
    pub unreadable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FolderScan {
    pub root: PathBuf,
    pub entries: Vec<FolderEntry>,
    /// 파일·깊이 상한에 걸려 일부만 봤다.
    pub truncated: bool,
}

fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// 폴더를 훑는다. 파일별 댓글 수는 `store` 의 저장 파일에서 읽는다.
pub fn scan(root: &Path, store: &dyn CommentStore) -> Result<FolderScan, String> {
    let root =
        fs::canonicalize(root).map_err(|e| format!("{} 폴더 열기 실패: {e}", root.display()))?;
    if !root.is_dir() {
        return Err(format!("{} 는 폴더가 아님", root.display()));
    }
    let mut files = Vec::new();
    let mut truncated = false;
    walk(&root, 0, &mut files, &mut truncated)
        .map_err(|e| format!("{} 읽기 실패: {e}", root.display()))?;
    let mut entries: Vec<FolderEntry> = files
        .into_iter()
        .map(|path| {
            let path = store::normalize(&path).unwrap_or(path);
            let relative = path
                .strip_prefix(&root)
                .map(|r| {
                    r.components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/")
                })
                .unwrap_or_else(|_| path.display().to_string());
            let (comments, missing, unreadable) = match store.load(&path) {
                Ok(Some(file)) => (
                    file.comments.len(),
                    file.comments
                        .iter()
                        .filter(|c| c.anchor_status() == AnchorStatus::Missing)
                        .count(),
                    false,
                ),
                Ok(None) => (0, 0, false),
                Err(_) => (0, 0, true),
            };
            FolderEntry {
                path,
                relative,
                comments,
                missing,
                unreadable,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        a.relative
            .to_lowercase()
            .cmp(&b.relative.to_lowercase())
            .then_with(|| a.relative.cmp(&b.relative))
    });
    Ok(FolderScan {
        root,
        entries,
        truncated,
    })
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, truncated: &mut bool) -> io::Result<()> {
    let mut children: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        if out.len() >= MAX_FILES {
            *truncated = true;
            return Ok(());
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        // file_type 은 링크를 따라가지 않는다: 링크 폴더는 건너뛰고, 링크 파일은 HTML 이면 담는다.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if SKIP_DIRS.contains(&name.as_ref()) {
                continue;
            }
            if depth + 1 > MAX_DEPTH {
                *truncated = true;
                continue;
            }
            // 읽을 수 없는 하위 폴더(권한 등)는 건너뛴다.
            let _ = walk(&path, depth + 1, out, truncated);
        } else if is_html(&path) && (kind.is_file() || path.is_file()) {
            out.push(path);
        }
    }
    Ok(())
}

/// 기능 데이터 폴더의 작업 기록(작업 폴더와 화면 배치).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub folder: Option<PathBuf>,
    /// 화면 배치. 이전 기록에는 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<crate::PaneLayout>,
}

pub fn workspace_path(data_root: &Path) -> PathBuf {
    data_root.join("workspace.json")
}

/// 기록이 없으면 `Ok(None)`.
pub fn load_workspace(data_root: &Path) -> Result<Option<Workspace>, String> {
    let path = workspace_path(data_root);
    match fs::read_to_string(&path) {
        Ok(t) => serde_json::from_str(&t)
            .map(Some)
            .map_err(|e| format!("{} 형식 오류: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} 읽기 실패: {e}", path.display())),
    }
}

pub fn save_workspace(data_root: &Path, workspace: &Workspace) -> Result<(), String> {
    fs::create_dir_all(data_root)
        .map_err(|e| format!("{} 폴더 생성 실패: {e}", data_root.display()))?;
    let path = workspace_path(data_root);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(workspace).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(|e| format!("{} 쓰기 실패: {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("{} 바꾸기 실패: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{AnchorState, Comment, CommentFile, DocumentMeta, FILE_FORMAT},
        store::{AppDataStore, SidecarStore},
    };

    fn temp_dir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("html-review-folder-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::canonicalize(d).unwrap()
    }

    #[test]
    fn scan_includes_subfolders_and_skips_hidden_and_node_modules() {
        let d = temp_dir("scan");
        for f in [
            "b.html",
            "A.htm",
            "notes.txt",
            "sub/c.HTML",
            "sub/deep/d.html",
            ".hidden/e.html",
            "node_modules/pkg/f.html",
            ".x.html",
        ] {
            let p = d.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "<p>x</p>").unwrap();
        }
        let s = scan(&d, &SidecarStore).unwrap();
        let rel: Vec<_> = s.entries.iter().map(|e| e.relative.as_str()).collect();
        assert_eq!(
            rel,
            vec!["A.htm", "b.html", "sub/c.HTML", "sub/deep/d.html"]
        );
        assert!(!s.truncated);
        assert!(
            scan(&d.join("b.html"), &SidecarStore).is_err(),
            "파일은 폴더가 아님"
        );
        assert!(scan(&d.join("nope"), &SidecarStore).is_err());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn scan_counts_comments_and_missing_from_the_store() {
        let d = temp_dir("counts");
        let doc = d.join("a.html");
        fs::write(&doc, "<p>x</p>").unwrap();
        fs::write(d.join("broken.html"), "<p>y</p>").unwrap();
        let store = AppDataStore::new(d.join("data"));
        let comment = |id: &str, missing: bool| Comment {
            id: id.into(),
            anchor_state: missing.then(|| AnchorState {
                status: AnchorStatus::Missing,
                checked_at: "t".into(),
            }),
            ..Default::default()
        };
        store
            .save(
                &doc,
                &CommentFile {
                    format: FILE_FORMAT,
                    document: DocumentMeta::default(),
                    comments: vec![comment("1", false), comment("2", true)],
                },
            )
            .unwrap();
        let broken = store.location(&d.join("broken.html"));
        fs::create_dir_all(broken.parent().unwrap()).unwrap();
        fs::write(broken, "{bad").unwrap();
        let s = scan(&d, &store).unwrap();
        let a = &s.entries[0];
        assert_eq!(
            (a.relative.as_str(), a.comments, a.missing),
            ("a.html", 2, 1)
        );
        assert!(s.entries[1].unreadable);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn workspace_round_trip() {
        let d = temp_dir("ws");
        assert_eq!(load_workspace(&d).unwrap(), None);
        let w = Workspace {
            folder: Some(d.join("site")),
            layout: None,
        };
        save_workspace(&d.join("data"), &w).unwrap();
        assert_eq!(load_workspace(&d.join("data")).unwrap(), Some(w.clone()));
        // 배치를 더한 기록, 그리고 배치가 없던 이전 기록도 읽힌다.
        let with_layout = Workspace {
            layout: Some(crate::PaneLayout {
                left_width: 300.0,
                right_collapsed: true,
                ..Default::default()
            }),
            ..w
        };
        save_workspace(&d.join("data"), &with_layout).unwrap();
        assert_eq!(load_workspace(&d.join("data")).unwrap(), Some(with_layout));
        fs::write(workspace_path(&d.join("old")), "").ok();
        fs::create_dir_all(d.join("old")).unwrap();
        fs::write(workspace_path(&d.join("old")), r#"{"folder": "/x"}"#).unwrap();
        assert_eq!(
            load_workspace(&d.join("old")).unwrap().unwrap().layout,
            None
        );
        let _ = fs::remove_dir_all(d);
    }
}
