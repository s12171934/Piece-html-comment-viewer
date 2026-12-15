//! HTML 리뷰 하네스. 셸(mac-module-shell)이 아직 없으므로 계약의 셸 역할을 최소로 흉내 낸다.
//!
//! ```text
//! html-review-harness <파일.html> [--store-beside-file | --store-app-data] [--data-dir <폴더>] [--activate]
//! ```
//! 환경변수: `HTML_REVIEW_STORE_BESIDE_FILE=1|0`, `HTML_REVIEW_DATA_DIR=<폴더>`.

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod board;
mod options;

fn main() {
    let opts = match options::Options::parse(std::env::args().skip(1), |k| std::env::var(k).ok()) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n\n{}", options::USAGE);
            std::process::exit(2);
        }
    };
    #[cfg(target_os = "macos")]
    if let Err(e) = app::run(opts) {
        eprintln!("[harness] 실패: {e}");
        std::process::exit(1);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = opts;
        eprintln!("macOS 전용입니다.");
        std::process::exit(1);
    }
}
