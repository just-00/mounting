use anyhow::{bail, Result};
use mounting_lib::routes::sixfoot::{self, SixfootProvider};
use mounting_lib::routes::two_bulu::{self, TwoBuluProvider};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let provider = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("用法: route_provider_test <2bulu|sixfoot> <search|detail> [参数...]"))?;
    let action = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("缺少 action: search 或 detail"))?;

    match (provider.as_str(), action.as_str()) {
        ("2bulu", "search") => {
            let keyword = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("search 需要关键词，例如: 武功山"))?;
            let client = two_bulu::client()?;
            let routes = TwoBuluProvider::search(&client, &keyword).await?;
            println!("两步路搜索「{keyword}」: {} 条", routes.len());
            for route in routes {
                println!("- {} ({}) {:?}", route.title, route.external_id, route.distance);
            }
        }
        ("2bulu", "detail") => {
            let external_id = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("detail 需要 external_id，例如: 123456"))?;
            let client = two_bulu::client()?;
            let route = TwoBuluProvider::detail(&client, &external_id).await?;
            println!("{}", serde_json::to_string_pretty(&route)?);
        }
        ("sixfoot", "search") => {
            let keyword = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("search 需要关键词，例如: 武功山"))?;
            let client = sixfoot::client()?;
            let routes = SixfootProvider::search(&client, &keyword).await?;
            println!("六只脚搜索「{keyword}」: {} 条", routes.len());
            for route in routes {
                println!("- {} ({}) {:?}", route.title, route.external_id, route.distance);
            }
        }
        ("sixfoot", "detail") => {
            let external_id = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("detail 需要 external_id，例如: 123456"))?;
            let client = sixfoot::client()?;
            let route = SixfootProvider::detail(&client, &external_id).await?;
            println!("{}", serde_json::to_string_pretty(&route)?);
        }
        _ => bail!("未知 provider 或 action。provider: 2bulu | sixfoot；action: search | detail"),
    }

    Ok(())
}
