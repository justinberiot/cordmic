use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::error::Error;
use std::time::Duration;

#[cfg(target_os = "macos")]
const SERVICE: &str = "cordmic.discord.oauth";
const TOKEN_URL: &str = "https://discord.com/api/oauth2/token";

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
}

#[cfg(target_os = "macos")]
fn entry(id: &str, kind: &str) -> Result<keyring::Entry, Box<dyn Error>> {
    Ok(keyring::Entry::new(SERVICE, &format!("{id}:{kind}"))?)
}

#[cfg(target_os = "macos")]
pub fn store_secret(id: &str, secret: &str) -> Result<(), Box<dyn Error>> {
    entry(id, "client-secret")?.set_password(secret)?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn store_tokens(id: &str, tokens: &Tokens) -> Result<(), Box<dyn Error>> {
    entry(id, "tokens")?.set_password(&serde_json::to_string(tokens)?)?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn load_tokens(id: &str) -> Result<Tokens, Box<dyn Error>> {
    let json = entry(id, "tokens")?
        .get_password()
        .map_err(|_| "no OAuth tokens in Keychain; click Authorize in Cordmic Settings")?;
    Ok(serde_json::from_str(&json)?)
}

#[cfg(target_os = "macos")]
pub fn load_secret(id: &str) -> Result<String, Box<dyn Error>> {
    Ok(entry(id, "client-secret")?
        .get_password()
        .map_err(|_| "no Client Secret in Keychain; click Authorize in Cordmic Settings")?)
}

// Keep token responses and credentials out of error output, including HTTP error bodies.
fn exchange(
    config: &Config,
    secret: &str,
    fields: &[(&str, &str)],
) -> Result<Tokens, Box<dyn Error>> {
    #[derive(Deserialize)]
    struct TokenResponse {
        access_token: String,
        refresh_token: String,
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?;
    let response = client
        .post(TOKEN_URL)
        .basic_auth(&config.client_id, Some(secret))
        .form(fields)
        .send()
        .map_err(|err| format!("token request failed: {err}"))?;
    if !response.status().is_success() {
        return Err(format!("Discord token exchange failed (HTTP {}); check Client ID, Secret, redirect URI and authorization", response.status()).into());
    }
    let body: TokenResponse = response
        .json()
        .map_err(|_| "invalid Discord token response")?;
    Ok(Tokens {
        access_token: body.access_token,
        refresh_token: body.refresh_token,
    })
}

pub fn exchange_code(config: &Config, secret: &str, code: &str) -> Result<Tokens, Box<dyn Error>> {
    exchange(
        config,
        secret,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", crate::config::REDIRECT_URI),
        ],
    )
}

#[cfg(target_os = "macos")]
pub fn refresh(config: &Config, tokens: &Tokens) -> Result<Tokens, Box<dyn Error>> {
    let secret = load_secret(&config.client_id)?;
    exchange(
        config,
        &secret,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh_token),
        ],
    )
}
