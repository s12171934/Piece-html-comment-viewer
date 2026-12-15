use html_review::{HtmlReviewFactory, SIDEBAR_ICON};
use module_api::ModuleFactory;
use module_host::PiecePresentation;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let descriptor = HtmlReviewFactory::new(std::path::PathBuf::new()).descriptor();
    // piece.json 의 `presentation` 과 같아야 한다(테스트 `piece_manifest_matches_module_declaration`).
    let presentation = PiecePresentation::from_descriptor(&descriptor, SIDEBAR_ICON);
    presentation
        .validate()
        .map_err(|e| format!("보드 형식 위반: {}", e.join("; ")))?;
    serde_json::to_writer_pretty(std::io::stdout().lock(), &presentation)?;
    println!();
    Ok(())
}
