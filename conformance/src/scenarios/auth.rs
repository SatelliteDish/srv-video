//! Logging in, and what a login lets you do.
use anyhow::Result;
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

use crate::{check_eq, harness::{Ctx, account}};

pub async fn health_is_for_admins(ctx: Arc<Ctx>) -> Result<()> {
    let refused = ctx.get("/api/v1/health").send().await?.expect(StatusCode::UNAUTHORIZED)?;
    anyhow::ensure!(refused.json()?["error"].is_string(), "errors should be {{\"error\": ...}}, got {}", refused.text());
    let bob = ctx.login(&account("Bob").await?).await?;
    ctx.get("/api/v1/health").token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;

    let health = ctx.get("/api/v1/health").token(&ctx.admin_token().await?).send().await?.ok()?.json()?;
    anyhow::ensure!(health["version"].is_string(), "no version in {health}");
    anyhow::ensure!(health["build"].is_string(), "no build in {health}");
    anyhow::ensure!(health["features"]["server_control"].is_boolean(), "no server_control in {health}");
    check_eq!(health["features"]["transcoding"], json!(ctx.host.transcoding), "whether it says it transcodes");
    Ok(())
}

pub async fn logins_report_who_you_are(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.login_for(ctx.admin(), &ctx.audience()).await?.ok()?.json()?;
    check_eq!(admin["is_admin"], json!(true), "the admin's login");
    check_eq!(admin["fingerprint"], json!(ctx.admin().fingerprint()), "the admin's fingerprint");
    anyhow::ensure!(admin["expires_at"].is_u64(), "no expiry in {admin}");

    let bob = account("Bob").await?;
    let login = ctx.login_for(&bob, &ctx.audience()).await?.ok()?.json()?;
    check_eq!(login["is_admin"], json!(false), "anyone else's login");
    check_eq!(login["fingerprint"], json!(bob.fingerprint()), "their fingerprint");
    Ok(())
}

pub async fn server_routes_are_for_admins(ctx: Arc<Ctx>) -> Result<()> {
    let admin = ctx.admin_token().await?;
    let bob = ctx.login(&account("Bob").await?).await?;
    ctx.get("/api/v1/server").token(&admin).send().await?.ok()?;
    ctx.get("/api/v1/server").token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.post("/api/v1/server/shutdown").token(&bob).send().await?.expect(StatusCode::FORBIDDEN)?;
    ctx.get("/api/v1/server").send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.post("/api/v1/server/shutdown").send().await?.expect(StatusCode::UNAUTHORIZED)?;
    ctx.get("/api/v1/server").token("forged.token.here").send().await?.expect(StatusCode::UNAUTHORIZED)?;
    Ok(())
}

pub async fn logins_for_another_host_are_refused(ctx: Arc<Ctx>) -> Result<()> {
    let res = ctx.login_for(ctx.admin(), "evil.example").await?.expect(StatusCode::UNAUTHORIZED)?;
    anyhow::ensure!(res.json()?["error"].is_string(), "errors should be {{\"error\": ...}}, got {}", res.text());
    Ok(())
}

/// Two hosts can share an origin, so an audience naming another path is another host.
pub async fn logins_for_another_path_are_refused(ctx: Arc<Ctx>) -> Result<()> {
    let other = format!("{}/another-host", ctx.audience());
    ctx.login_for(ctx.admin(), &other).await?.expect(StatusCode::UNAUTHORIZED)?;
    Ok(())
}

pub async fn nonces_are_single_use_and_bound_to_a_key(ctx: Arc<Ctx>) -> Result<()> {
    let bob = account("Bob").await?;
    let mut body: Value = ctx.signed_challenge(ctx.admin(), &ctx.audience()).await?;
    let signed_by_admin = body["signature"].clone();

    // Signed by someone else: refused, and that doesn't help anyone later.
    let message = format!("srv-auth-v1\n{}\n{}", ctx.audience(), body["nonce"].as_str().unwrap_or_default());
    body["signature"] = bob.sign(message.as_bytes()).into();
    ctx.post("/api/v1/auth/token").json(&body).send().await?.expect(StatusCode::UNAUTHORIZED)?;

    // A nonce is only good once, even signed properly.
    let mut body = ctx.signed_challenge(ctx.admin(), &ctx.audience()).await?;
    ctx.post("/api/v1/auth/token").json(&body).send().await?.ok()?;
    ctx.post("/api/v1/auth/token").json(&body).send().await?.expect(StatusCode::UNAUTHORIZED)?;

    // A nonce nobody issued.
    body["nonce"] = "made-up".into();
    body["signature"] = signed_by_admin;
    ctx.post("/api/v1/auth/token").json(&body).send().await?.expect(StatusCode::UNAUTHORIZED)?;
    Ok(())
}
