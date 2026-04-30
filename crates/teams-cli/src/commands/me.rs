use crate::output::print_json;
use anyhow::Result;
use teams_api::TeamsClient;

pub async fn run(client: &TeamsClient) -> Result<()> {
    let user = client.me().await?;
    print_json(&user)?;
    Ok(())
}
