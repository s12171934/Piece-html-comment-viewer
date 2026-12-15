//! 댓글 저장소. 문서(HTML 경로) 하나에 저장 파일 하나를 둔다.
//!
//! - [`SidecarStore`] — HTML 옆 `<파일이름>.comments.json`.
//! - [`AppDataStore`] — 앱 데이터 폴더 `<root>/documents/<경로 해시>.json`. 문서 키는 정규화
//!   경로의 SHA-256 이고, 내용 해시는 파일 안 메타데이터로만 기록한다(내용이 바뀌어도 같은 문서).
//!
//! 모두 작업 스레드에서 호출된다(메인을 막지 않는다).

use crate::model::{CommentFile, FILE_FORMAT};
use sha2::{Digest, Sha256};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreKind {
    Sidecar,
    AppData,
}

impl fmt::Display for StoreKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StoreKind::Sidecar => "파일 옆 sidecar",
            StoreKind::AppData => "앱 데이터 폴더",
        })
    }
}

pub trait CommentStore: Send + Sync {
    fn kind(&self) -> StoreKind;
    /// 정규화한 문서 경로에 대응하는 저장 파일 위치.
    fn location(&self, document: &Path) -> PathBuf;

    /// 저장 파일이 없으면 `Ok(None)`.
    fn load(&self, document: &Path) -> Result<Option<CommentFile>, String> {
        let path = self.location(document);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{} 읽기 실패: {e}", path.display())),
        };
        let file: CommentFile = serde_json::from_str(&text)
            .map_err(|e| format!("{} 형식 오류: {e}", path.display()))?;
        if file.format > FILE_FORMAT {
            return Err(format!(
                "{} 는 더 새로운 형식({})",
                path.display(),
                file.format
            ));
        }
        Ok(Some(file))
    }

    /// 임시 파일에 쓴 뒤 바꿔 넣는다. 저장한 위치를 돌려준다.
    fn save(&self, document: &Path, file: &CommentFile) -> Result<PathBuf, String> {
        let path = self.location(document);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| format!("{} 폴더 생성 실패: {e}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("{} 쓰기 실패: {e}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|e| format!("{} 바꾸기 실패: {e}", path.display()))?;
        Ok(path)
    }
}

/// HTML 옆 sidecar.
#[derive(Default)]
pub struct SidecarStore;

impl CommentStore for SidecarStore {
    fn kind(&self) -> StoreKind {
        StoreKind::Sidecar
    }
    fn location(&self, document: &Path) -> PathBuf {
        let name = document
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        document.with_file_name(format!("{name}.comments.json"))
    }
}

/// 앱 데이터 폴더. 루트는 팩터리 생성 때 주입한다.
pub struct AppDataStore {
    root: PathBuf,
}

impl AppDataStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    /// 정규화 경로 기반 문서 키.
    pub fn document_key(document: &Path) -> String {
        hex(&Sha256::digest(document.to_string_lossy().as_bytes()))[..32].to_string()
    }
}

impl CommentStore for AppDataStore {
    fn kind(&self) -> StoreKind {
        StoreKind::AppData
    }
    fn location(&self, document: &Path) -> PathBuf {
        self.root
            .join("documents")
            .join(format!("{}.json", Self::document_key(document)))
    }
}

/// 경로 정규화: 실제 파일이면 `canonicalize`, 아니면 절대 경로.
pub fn normalize(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(p) => Ok(p),
        Err(_) if path.is_absolute() => Ok(path.to_path_buf()),
        Err(_) => Ok(std::env::current_dir()?.join(path)),
    }
}

/// 내용 해시(SHA-256 hex).
pub fn content_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comment, DocumentMeta};

    fn temp_dir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("html-review-store-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::canonicalize(d).unwrap()
    }

    fn sample(doc: &Path) -> CommentFile {
        CommentFile {
            format: FILE_FORMAT,
            document: DocumentMeta {
                path: doc.display().to_string(),
                content_hash: "h".into(),
                saved_at: "t".into(),
            },
            comments: vec![Comment {
                id: "fb-1".into(),
                message: "메모".into(),
                ..Default::default()
            }],
        }
    }

    #[test]
    fn sidecar_round_trip() {
        let dir = temp_dir("sidecar");
        let doc = dir.join("page.html");
        fs::write(&doc, "<p>x</p>").unwrap();
        let s = SidecarStore;
        assert_eq!(s.load(&doc).unwrap(), None);
        let saved = s.save(&doc, &sample(&doc)).unwrap();
        assert_eq!(saved, dir.join("page.html.comments.json"));
        assert_eq!(s.load(&doc).unwrap(), Some(sample(&doc)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn app_data_round_trip_keyed_by_path_not_content() {
        let dir = temp_dir("appdata");
        let doc = dir.join("page.html");
        fs::write(&doc, "<p>x</p>").unwrap();
        let s = AppDataStore::new(dir.join("data"));
        let saved = s.save(&doc, &sample(&doc)).unwrap();
        assert!(saved.starts_with(dir.join("data/documents")));
        fs::write(&doc, "<p>changed</p>").unwrap();
        assert_eq!(s.load(&doc).unwrap(), Some(sample(&doc)));
        assert_ne!(s.location(&doc), s.location(&dir.join("other.html")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_an_error_not_empty() {
        let dir = temp_dir("corrupt");
        let doc = dir.join("a.html");
        fs::write(SidecarStore.location(&doc), "{not json").unwrap();
        assert!(SidecarStore.load(&doc).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
