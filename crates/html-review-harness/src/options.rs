use std::path::PathBuf;

pub const USAGE: &str = "사용법: html-review-harness [<파일.html>] [--folder <폴더>] [--store-beside-file | --store-app-data] [--data-dir <폴더>] [--activate] [--board-window]
  <파일.html>          시작할 때 열 파일(없으면 빈 화면, 왼쪽에서 고른다)
  --folder <폴더>       시작할 때 작업 폴더로 고른다(폴더 선택 패널을 쓴 것과 같은 set-folder 명령)
  --store-beside-file  댓글을 HTML 옆 <파일>.comments.json 에 저장(설정 storeBesideFile=true 로 기록)
  --store-app-data     앱 데이터 폴더에 저장(설정 storeBesideFile=false 로 기록)
  --data-dir <폴더>     설정·앱 데이터 루트(기본: ~/Library/Application Support/mac-html-review-harness)
  --activate           창을 띄울 때 앱을 앞으로 가져온다(기본은 다른 앱의 포커스를 건드리지 않음)
  --board-window       보드 기본 창 크기(960 × 680 pt)로 띄운다(좁은 피스 폭 확인용)
환경변수: HTML_REVIEW_STORE_BESIDE_FILE=1|0, HTML_REVIEW_DATA_DIR=<폴더>";

#[derive(Debug, PartialEq)]
pub struct Options {
    pub html: Option<PathBuf>,
    pub folder: Option<PathBuf>,
    /// `Some` 이면 시작 전에 설정 `storeBesideFile` 에 기록한다. `None` 이면 저장된 설정을 쓴다.
    pub store_beside_file: Option<bool>,
    pub data_dir: PathBuf,
    pub activate: bool,
    /// 보드 기본 창 크기로 띄운다(좁은 피스 폭 확인용).
    pub board_window: bool,
}

impl Options {
    pub fn parse(
        args: impl IntoIterator<Item = String>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let mut html = None;
        let mut beside = env("HTML_REVIEW_STORE_BESIDE_FILE")
            .map(|v| matches!(v.as_str(), "1" | "true" | "yes"));
        let mut data_dir = env("HTML_REVIEW_DATA_DIR").map(PathBuf::from);
        let mut activate = false;
        let mut board_window = false;
        let mut folder = None;
        let mut args = args.into_iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--store-beside-file" => beside = Some(true),
                "--store-app-data" => beside = Some(false),
                "--activate" => activate = true,
                "--board-window" => board_window = true,
                "--folder" => {
                    folder = Some(PathBuf::from(
                        args.next().ok_or("--folder 뒤에 폴더가 필요합니다")?,
                    ))
                }
                "--data-dir" => {
                    data_dir = Some(
                        args.next()
                            .ok_or("--data-dir 뒤에 폴더가 필요합니다")?
                            .into(),
                    )
                }
                "-h" | "--help" => return Err("도움말".into()),
                s if s.starts_with('-') => return Err(format!("알 수 없는 옵션 {s}")),
                s if html.is_none() => html = Some(PathBuf::from(s)),
                s => return Err(format!("인자가 너무 많습니다: {s}")),
            }
        }
        let data_dir = match data_dir {
            Some(d) => d,
            None => PathBuf::from(env("HOME").ok_or("HOME 이 없습니다")?)
                .join("Library/Application Support/mac-html-review-harness"),
        };
        Ok(Self {
            html,
            folder,
            store_beside_file: beside,
            data_dir,
            activate,
            board_window,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(map: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            map.iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn parses_args_and_env() {
        let o = Options::parse(["a.html".to_string()], env(&[("HOME", "/h")])).unwrap();
        assert_eq!(o.store_beside_file, None);
        assert_eq!(
            o.data_dir,
            PathBuf::from("/h/Library/Application Support/mac-html-review-harness")
        );
        let o = Options::parse(
            ["--store-beside-file", "a.html", "--data-dir", "/d"].map(String::from),
            env(&[("HTML_REVIEW_STORE_BESIDE_FILE", "0")]),
        )
        .unwrap();
        assert_eq!(o.store_beside_file, Some(true));
        assert_eq!(o.data_dir, PathBuf::from("/d"));
        let o = Options::parse(
            ["a.html".to_string()],
            env(&[
                ("HTML_REVIEW_STORE_BESIDE_FILE", "1"),
                ("HTML_REVIEW_DATA_DIR", "/x"),
            ]),
        )
        .unwrap();
        assert_eq!(
            (o.store_beside_file, o.data_dir),
            (Some(true), PathBuf::from("/x"))
        );
        // 파일 없이 폴더만 줄 수 있다.
        let o = Options::parse(
            ["--folder", "/site"].map(String::from),
            env(&[("HOME", "/h")]),
        )
        .unwrap();
        assert_eq!((o.html, o.folder), (None, Some(PathBuf::from("/site"))));
        assert!(!o.board_window);
        let o = Options::parse(
            ["a.html", "--board-window"].map(String::from),
            env(&[("HOME", "/h")]),
        )
        .unwrap();
        assert!(o.board_window);
        assert!(Options::parse(["--folder".to_string()], env(&[("HOME", "/h")])).is_err());
        assert!(Options::parse(["--bogus".to_string()], env(&[])).is_err());
    }
}
