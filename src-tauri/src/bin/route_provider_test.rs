use anyhow::{bail, Result};
use mounting_lib::routes::two_bulu::TwoBuluProvider;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let provider = args.next().ok_or_else(|| {
        anyhow::anyhow!("用法: route_provider_test <2bulu> <search|detail> [参数...]")
    })?;
    let action = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("缺少 action: search 或 detail"))?;

    match (provider.as_str(), action.as_str()) {
        ("2bulu", "search") => {
            let keyword = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("search 需要关键词，例如: 武功山"))?;
            let storage_root = storage_root_from_env()?;
            let routes = TwoBuluProvider::search(&storage_root, &keyword, 1, "0").await?;
            println!("两步路搜索「{keyword}」: {} 条", routes.0.len());
            for route in routes.0 {
                println!(
                    "- {} ({}) {:?}",
                    route.title, route.external_id, route.distance
                );
            }
        }
        ("2bulu", "detail") => {
            let external_id = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("detail 需要 external_id，例如: 123456"))?;
            let storage_root = storage_root_from_env()?;
            let source_url = args.next();
            let route =
                TwoBuluProvider::detail(&storage_root, &external_id, source_url.as_deref()).await?;
            println!("{}", serde_json::to_string_pretty(&route)?);
        }
        _ => bail!("未知 provider 或 action。provider: 2bulu；action: search | detail"),
    }

    Ok(())
}

fn storage_root_from_env() -> Result<PathBuf> {
    if let Ok(root) = std::env::var("MOUNTING_STORAGE_ROOT") {
        return Ok(PathBuf::from(root));
    }
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sign"))
}
