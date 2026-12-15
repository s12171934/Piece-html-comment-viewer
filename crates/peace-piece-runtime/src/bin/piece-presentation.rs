use html_review::HtmlReviewFactory;
use module_api::{ModuleFactory, SettingKind};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let descriptor = HtmlReviewFactory::new(std::path::PathBuf::new()).descriptor();
    let sidebar = descriptor
        .menu_entry
        .map(|_| json!({ "icon": "doc.text.magnifyingglass", "visibleByDefault": true }));
    let settings: Vec<_> = descriptor
        .settings
        .iter()
        .map(|setting| {
            let SettingKind::Toggle { default } = setting.kind;
            json!({ "key": setting.key, "title": setting.title, "defaultValue": default })
        })
        .collect();
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"sidebar": sidebar, "settings": settings}),
    )?;
    println!();
    Ok(())
}
