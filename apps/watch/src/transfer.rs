//! Sends settings to another of this person's devices, or takes them from one. The device that's sending
//! shows a code, as a QR code for a phone and as text for anything else.
use anyhow::{Context as _, Result, bail};
use clap::{Args, Subcommand};
use qrcode::{Color, EcLevel, QrCode};
use srv_core::{
    account,
    host::connection::Connection,
    transfer::{self, Contents, Link, Offer, Parts},
};
use std::io::{self, BufRead as _, IsTerminal as _, Write as _};

#[derive(Debug, Subcommand)]
pub enum TransferCommand {
    /// Show a code that gives your phone or another computer the feeds you follow
    Send(SendArgs),
    /// Take what another device is sending, using its code
    Receive(ReceiveArgs),
}

#[derive(Debug, Args)]
pub struct SendArgs {
    /// Send your accounts as well, with their private keys. Whoever gets those can act as you
    #[arg(long)]
    accounts: bool,
    /// Leave out the feeds you follow
    #[arg(long)]
    no_follows: bool,
    /// Leave out the address of the host you manage
    #[arg(long)]
    no_host: bool,
    /// Send to the first device with the code, without asking
    #[arg(short, long)]
    yes: bool,
}

#[derive(Debug, Args)]
pub struct ReceiveArgs {
    /// The code the other device is showing
    code: String,
    /// Save what arrives without asking
    #[arg(short, long)]
    yes: bool,
}

pub async fn run(command: TransferCommand) -> Result<()> {
    match command {
        TransferCommand::Send(args) => send(args).await,
        TransferCommand::Receive(args) => receive(args).await,
    }
}

/// Found out before anything starts, rather than once the other device is waiting.
fn check_can_ask(yes: bool) -> Result<()> {
    if !yes && !io::stdin().is_terminal() {
        bail!("this asks before going ahead, and there's nobody to ask: use --yes to go ahead anyway");
    }
    Ok(())
}

async fn ask(question: String) -> Result<bool> {
    tokio::task::spawn_blocking(move || {
        print!("{question} [y/N] ");
        io::stdout().flush()?;
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    })
    .await?
}

async fn send(SendArgs { accounts, no_follows, no_host, yes }: SendArgs) -> Result<()> {
    check_can_ask(yes)?;
    let contents = Contents::gather(Parts { follows: !no_follows, host: !no_host, accounts })?;
    if contents.is_empty() {
        bail!("there's nothing to send");
    }
    let offer = Offer::start(&transfer::server()).await?;
    let link = offer.link().to_string();
    println!("Sending {}.", contents.describe());
    if accounts {
        println!("This includes your private keys, so only show the code to your own device.");
    }
    if io::stdout().is_terminal() {
        println!("\nOn your phone, open srv, choose Accounts, then Get from another device, and scan this:\n\n{}", draw(&link)?);
    }
    println!("On another computer, run:\n\n  srv-watch transfer receive '{link}'\n\nThe code works once, for 10 minutes. Waiting…");

    let answered = offer.answered().await?;
    let device = answered.device.clone();
    if !yes && !ask(format!("\"{device}\" has the code. Send it {}?", contents.describe())).await? {
        bail!("nothing was sent");
    }
    answered.send(&contents).await?;
    println!("Sent to \"{device}\"");
    Ok(())
}

async fn receive(ReceiveArgs { code, yes }: ReceiveArgs) -> Result<()> {
    check_can_ask(yes)?;
    let link = Link::parse(&code)?;
    println!("Waiting for the other device. It may be asking you to go ahead there.");
    let contents = transfer::receive(&link, &transfer::device_name()).await?;
    if contents.is_empty() {
        println!("The other device had nothing to send");
        return Ok(());
    }
    println!("\nThe other device sent {}:", contents.describe());
    print!("{}", list(&contents));
    if !yes && !ask("Add these to this computer?".into()).await? {
        bail!("nothing was saved");
    }
    // Someone who's already chosen a host to manage shouldn't have it changed by getting their feeds.
    let saved = contents.only(Parts { follows: true, host: !Connection::is_chosen(), accounts: true }).save()?;
    println!("Added {} and {}. What was already here is as it was.", count(saved.follows, "feed"), count(saved.accounts, "account"));
    if saved.host {
        println!("The desktop app will manage the host above.");
    } else if contents.host.is_some() {
        println!("The desktop app is already managing a host, so it wasn't changed. You can change it in Hosting, under Settings.");
    }
    Ok(())
}

fn count(n: usize, what: &str) -> String {
    format!("{n} new {what}{}", if n == 1 { "" } else { "s" })
}

/// Text from the other device can't move the cursor or change colours.
fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn list(contents: &Contents) -> String {
    let follows = contents.follows.iter().map(|follow| format!("  Feed     {}  {}\n", plain(&follow.summary.title), plain(&follow.url)));
    let accounts = contents.accounts.iter().map(|a| format!("  Account  {}  {}\n", a.display_name(), account::short_fingerprint(&a.fingerprint())));
    let host = contents.host.iter().map(|url| format!("  Host     {}\n", plain(url)));
    follows.chain(accounts).chain(host).collect()
}

/// Two rows of the code to a line. The colours are always the same, as not every phone can read a code
/// that's light on dark, which the terminal's own colours could make it.
fn draw(text: &str) -> Result<String> {
    const QUIET: i32 = 2;
    let code = QrCode::with_error_correction_level(text, EcLevel::L).context("the code is too long to draw")?;
    let width = code.width() as i32;
    let dark = |x: i32, y: i32| (0..width).contains(&x) && (0..width).contains(&y) && code[(x as usize, y as usize)] == Color::Dark;
    let shade = |dark: bool| if dark { 0 } else { 255 };
    let mut out = String::new();
    for y in (-QUIET..width + QUIET).step_by(2) {
        for x in -QUIET..width + QUIET {
            let (top, bottom) = (shade(dark(x, y)), shade(dark(x, y + 1)));
            out.push_str(&format!("\x1b[38;2;{top};{top};{top};48;2;{bottom};{bottom};{bottom}m▀"));
        }
        out.push_str("\x1b[0m\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use srv_core::{transfer::Follow, watch::FeedSummary};

    #[test]
    fn codes_are_square_with_space_around_them() {
        let drawn = draw("srv://transfer?code=1.AAAAAAAAAAAAAAAAAAAAAA.AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8").unwrap();
        let lines: Vec<_> = drawn.lines().collect();
        let wide = lines[0].matches('▀').count();
        assert!(lines.iter().all(|line| line.matches('▀').count() == wide));
        assert_eq!(lines.len(), wide.div_ceil(2));
        assert!(!lines[0].contains(";0;0;0m") && !lines[0].contains("38;2;0"), "the edge is all light");
    }

    #[test]
    fn what_arrives_cant_take_over_the_terminal() {
        let summary = FeedSummary { title: "\x1b[2JCats\n".into(), description: String::new(), link: String::new(), image: None };
        let contents = Contents { follows: vec![Follow { url: "https://a".into(), summary }], ..Default::default() };
        assert_eq!(list(&contents), "  Feed      [2JCats   https://a\n");
    }
}
