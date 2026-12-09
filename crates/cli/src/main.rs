//! 逆水寒丨工具箱指令列工具：台服官網登入 session 擷取與重用、簽到、領獎與每日抽獎。

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use nsh_benefits_core::benefits::{self, Mode, Selection};
use nsh_benefits_core::browser::{self, Endpoint};
use nsh_benefits_core::daily::{self, Outcome};
use nsh_benefits_core::{
    ACCOUNT_COOKIE, Client, Error, Site, Store, WindowState, bind_with_new_browser,
    default_browser_dir, default_browser_profile, default_store_path, expires_at, is_expired, mask,
    taipei,
};

#[derive(Debug, Parser)]
#[command(
    name = "nsh-benefits",
    version,
    about = "逆水寒丨工具箱：台服官網登入 session 擷取、簽到、領獎與每日抽獎"
)]
struct Cli {
    /// session 檔位置（預設依系統放在使用者資料目錄）。
    #[arg(long, global = true)]
    store: Option<PathBuf>,
    /// 本機 CDP 位址，例如 http://127.0.0.1:9222；優先於 --edge-udd。
    #[arg(long, global = true)]
    cdp_url: Option<String>,
    /// 瀏覽器使用者資料目錄（讀取其中的 DevToolsActivePort）；Chrome 也可指定。
    #[arg(long = "edge-udd", visible_alias = "browser-dir", global = true)]
    edge_udd: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SiteArg {
    Vip,
    Official,
    Anniversary2026,
}

impl From<SiteArg> for Site {
    fn from(value: SiteArg) -> Self {
        match value {
            SiteArg::Vip => Site::Vip,
            SiteArg::Official => Site::Official,
            SiteArg::Anniversary2026 => Site::Anniversary2026,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Target {
    All,
    Vip,
    Official,
    Anniversary2026,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 開啟活動頁並監看封包，等待你手動登入綁定後保存 session。
    Capture {
        site: SiteArg,
        /// 等待手動綁定的秒數。
        #[arg(long, default_value_t = 180)]
        wait: u64,
        /// 自動開啟專用的 Edge／Chrome（不需自行開 9222），綁定後為所有開放中的活動保存登入。
        #[arg(long)]
        launch: bool,
    },
    /// 用已保存的 session 呼叫 API 檢查是否仍有效。
    Status,
    /// session 失效時重新簽發；角色憑證也失效時改為要求手動綁定。
    Refresh {
        site: SiteArg,
        #[arg(long, default_value_t = 180)]
        wait: u64,
    },
    /// 用已擷取的角色憑證為另一個站簽發 session。
    Mint {
        site: SiteArg,
        /// 提供角色憑證的站，預設取第一個仍有效的 session。
        #[arg(long)]
        source: Option<SiteArg>,
    },
    /// 列出已保存的 session。
    List,
    /// 重新簽發 session；加 --browser 同時注入瀏覽器並重新載入頁面。
    Restore {
        site: SiteArg,
        #[arg(long)]
        browser: bool,
    },
    /// 伺服器端登出；加 --browser 同時清除瀏覽器登入資料（角色憑證保留）。
    Logout {
        site: SiteArg,
        #[arg(long)]
        browser: bool,
    },
    /// 查詢簽到、獎勵與每日抽獎；加 --claim 才實際簽到、領獎並投入已有的抽獎券（預設 5 張）。
    Benefits {
        target: Target,
        #[arg(long)]
        claim: bool,
        /// 每日抽獎投入張數（1～5）。
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..=5))]
        tickets: u64,
    },
    /// 每日排程用：重新簽發失效的登入，再對所有已設定站點簽到、領獎與投入抽獎。
    Daily {
        /// 每日抽獎投入張數（1～5）。
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..=5))]
        tickets: u64,
    },
}

struct Context {
    client: Client,
    store_path: PathBuf,
    endpoint: Endpoint,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let context = Context {
        client: Client::live(),
        store_path: cli.store.unwrap_or_else(default_store_path),
        endpoint: match cli.cdp_url {
            Some(url) => Endpoint::Url(url),
            None => Endpoint::ProfileDir(cli.edge_udd.unwrap_or_else(default_browser_dir)),
        },
    };
    let result = match cli.command {
        Command::Capture {
            launch: true, wait, ..
        } => launch_and_bind(&context, wait),
        Command::Capture { site, wait, .. } => capture(&context, site.into(), wait),
        Command::Status => status(&context),
        Command::Refresh { site, wait } => refresh(&context, site.into(), wait),
        Command::Mint { site, source } => mint(&context, site.into(), source.map(Site::from)),
        Command::List => list(&context),
        Command::Restore { site, browser } => restore(&context, site.into(), browser),
        Command::Logout { site, browser } => logout(&context, site.into(), browser),
        Command::Benefits {
            target,
            claim,
            tickets,
        } => run_benefits(&context, target, claim, tickets),
        Command::Daily { tickets } => run_daily(&context, tickets),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            println!("停止：{error}");
            ExitCode::from(1)
        }
    }
}

type CmdResult = Result<u8, Error>;

fn print_line(line: &str) {
    println!("{line}");
}

fn launch_and_bind(context: &Context, wait: u64) -> CmdResult {
    println!("== 一鍵綁定 ==");
    let profile = default_browser_profile();
    bind_with_new_browser(
        &context.client,
        &context.store_path,
        &profile,
        Duration::from_secs(wait),
        &mut print_line,
    )?;
    println!("已保存到 {}", context.store_path.display());
    Ok(0)
}

fn capture(context: &Context, site: Site, wait: u64) -> CmdResult {
    site.require_active(context.client.now())?;
    println!("== capture {} ==", site.label());
    let mut cdp = browser::connect(&context.endpoint)?;
    println!("已開啟：{}", site.page());
    println!("請在該分頁手動完成登入、驗證與角色綁定（工具不會繞過驗證）。");
    println!("監看封包中，最多等待 {wait} 秒 ...\n");
    let Some(found) = browser::capture(&mut cdp, site, Duration::from_secs(wait), &mut print_line)?
    else {
        println!("未擷取到 roleInfoToken。請確認已在頁面上完成綁定，或增加 --wait 秒數。");
        return Ok(2);
    };
    let session =
        context
            .client
            .build_session(site, &found.role_info_token, found.role_cookie.as_deref())?;
    let mut store = Store::load(&context.store_path)?;
    println!("\n已保存到 {}", context.store_path.display());
    println!(
        "  aid={} role_id={} server_id={}",
        session.aid.as_deref().unwrap_or("?"),
        session.role_id.as_deref().unwrap_or("?"),
        session.server_id.as_deref().unwrap_or("?")
    );
    println!("  account_token={}", mask(&session.account_token));
    println!("  roleInfoToken={}", mask(&found.role_info_token));
    store.insert(site, session);
    store.save(&context.store_path)?;
    Ok(0)
}

fn status(context: &Context) -> CmdResult {
    let store = Store::load(&context.store_path)?;
    if store.is_empty() {
        println!(
            "{} 沒有任何 session，先執行 capture。",
            context.store_path.display()
        );
        return Ok(2);
    }
    let now = context.client.now();
    let mut code = 0;
    for (site, session) in store.iter() {
        println!("== {} ==", site.label());
        if site.window_state(now) != WindowState::Active {
            println!("  臨時活動尚未開始或已到期，跳過連線。");
            continue;
        }
        if session
            .role_info_token
            .as_deref()
            .is_some_and(|token| is_expired(token, now))
        {
            println!("  roleInfoToken 已過期，需要重新 capture。");
            code = 1;
            continue;
        }
        match context.client.probe(site, session) {
            Ok(reply) if reply.is_ok() => println!(
                "  有效（code=0）  role_id={} server_id={}",
                session.role_id.as_deref().unwrap_or("?"),
                session.server_id.as_deref().unwrap_or("?")
            ),
            Ok(reply) => {
                println!(
                    "  無效：code={} message={}",
                    reply.code.map_or_else(|| "?".to_owned(), |c| c.to_string()),
                    reply.message.unwrap_or_default()
                );
                code = 1;
            }
            Err(error) => {
                println!("  請求失敗：{error}");
                code = 1;
            }
        }
    }
    Ok(code)
}

fn refresh(context: &Context, site: Site, wait: u64) -> CmdResult {
    let mut store = Store::load(&context.store_path)?;
    let now = context.client.now();
    if let Some(session) = store
        .get(site)
        .filter(|session| session.has_live_role_token(now))
    {
        println!("== refresh {} ==", site.label());
        let token = session.role_info_token.clone().unwrap_or_default();
        match context
            .client
            .build_session(site, &token, session.role_cookie.as_deref())
        {
            Ok(fresh) => {
                println!("已更新 {}", context.store_path.display());
                println!("  account_token={}", mask(&fresh.account_token));
                store.insert(site, fresh);
                store.save(&context.store_path)?;
                return Ok(0);
            }
            Err(error) => println!("  重新簽發失敗：{error}"),
        }
    } else {
        println!("roleInfoToken 已失效或不存在，改為要求手動綁定。");
    }
    capture(context, site, wait)
}

fn mint(context: &Context, site: Site, source: Option<Site>) -> CmdResult {
    let mut store = Store::load(&context.store_path)?;
    let now = context.client.now();
    let Some((_, source)) = store.role_source(source, now) else {
        println!("沒有可用的 roleInfoToken，先執行 capture。");
        return Ok(2);
    };
    if !source.has_live_role_token(now) {
        println!("roleInfoToken 已過期，請執行 capture 重新綁定。");
        return Ok(2);
    }
    let token = source.role_info_token.clone().unwrap_or_default();
    let cookie = source.role_cookie.clone();
    let session = context
        .client
        .build_session(site, &token, cookie.as_deref())?;
    println!("已保存 {site} 到 {}", context.store_path.display());
    println!("  account_token={}", mask(&session.account_token));
    store.insert(site, session);
    store.save(&context.store_path)?;
    Ok(0)
}

fn list(context: &Context) -> CmdResult {
    let store = Store::load(&context.store_path)?;
    if store.is_empty() {
        println!("尚無 session。");
        return Ok(0);
    }
    for (site, session) in store.iter() {
        let until = session
            .role_info_token
            .as_deref()
            .and_then(expires_at)
            .and_then(|exp| chrono::DateTime::from_timestamp(exp, 0))
            .map_or_else(
                || "?".to_owned(),
                |time| {
                    time.with_timezone(&taipei())
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                },
            );
        println!("{site}: {}", site.label());
        println!(
            "  aid={} role_id={} server_id={}",
            session.aid.as_deref().unwrap_or("?"),
            session.role_id.as_deref().unwrap_or("?"),
            session.server_id.as_deref().unwrap_or("?")
        );
        println!(
            "  captured_at={} roleInfoToken 有效期至 {until}",
            session.captured_at.as_deref().unwrap_or("?")
        );
        println!("  account_token={}", mask(&session.account_token));
    }
    Ok(0)
}

fn restore(context: &Context, site: Site, with_browser: bool) -> CmdResult {
    let mut store = Store::load(&context.store_path)?;
    let now = context.client.now();
    let Some((_, source)) = store.role_source(Some(site), now) else {
        println!("沒有可用的 roleInfoToken，先執行 capture。");
        return Ok(2);
    };
    if !source.has_live_role_token(now) {
        println!("roleInfoToken 已過期，需要使用者重新手動綁定（capture）。");
        return Ok(2);
    }
    let token = source.role_info_token.clone().unwrap_or_default();
    let cookie = source.role_cookie.clone();
    println!("== restore {} ==", site.label());
    let session = match context
        .client
        .build_session(site, &token, cookie.as_deref())
    {
        Ok(session) => session,
        Err(error) => {
            println!("  簽發失敗：{error}");
            return Ok(1);
        }
    };
    if with_browser {
        let mut cdp = browser::connect(&context.endpoint)?;
        browser::inject_account_token(&mut cdp, site, &session.account_token)?;
        println!("  已注入 {ACCOUNT_COOKIE} 並重新載入 {}", site.page());
    }
    println!("已更新 {}", context.store_path.display());
    println!(
        "  role_id={} server_id={} server_name={} role_name={}",
        session.role_id.as_deref().unwrap_or("?"),
        session.server_id.as_deref().unwrap_or("?"),
        session.server_name.as_deref().unwrap_or("?"),
        session.role_name.as_deref().unwrap_or("?")
    );
    store.insert(site, session);
    store.save(&context.store_path)?;
    Ok(0)
}

fn logout(context: &Context, site: Site, with_browser: bool) -> CmdResult {
    site.require_active(context.client.now())?;
    let store = Store::load(&context.store_path)?;
    let Some(session) = store
        .get(site)
        .filter(|session| !session.account_token.is_empty())
    else {
        println!("{site} 沒有已保存的 session。");
        return Ok(2);
    };
    println!("== logout {} ==", site.label());
    let reply = context.client.logout(site, &session.account_token)?;
    println!(
        "  伺服器登出：code={} message={}",
        reply.code.map_or_else(|| "?".to_owned(), |c| c.to_string()),
        reply.message.unwrap_or_default()
    );
    if with_browser {
        let mut cdp = browser::connect(&context.endpoint)?;
        browser::clear_login(&mut cdp, site)?;
        println!("  已清除 {ACCOUNT_COOKIE} 與 localStorage 角色 token 並重新載入");
    }
    println!("  roleInfoToken 仍有效，隨時可用 restore 恢復。");
    Ok(0)
}

fn run_benefits(context: &Context, target: Target, claim: bool, tickets: u64) -> CmdResult {
    let store = Store::load(&context.store_path)?;
    let selection = match target {
        Target::All => Selection::All,
        Target::Vip => Selection::Only(Site::Vip),
        Target::Official => Selection::Only(Site::Official),
        Target::Anniversary2026 => Selection::Only(Site::Anniversary2026),
    };
    let mode = if claim { Mode::Claim } else { Mode::Query };
    benefits::run_with_tickets(
        &context.client,
        &store,
        selection,
        mode,
        tickets,
        &mut print_line,
    )?;
    Ok(0)
}

fn run_daily(context: &Context, tickets: u64) -> CmdResult {
    let run = daily::run_once(
        &context.client,
        &context.store_path,
        Selection::All,
        tickets,
        &mut print_line,
    );
    match run.outcome {
        Outcome::Done => {
            println!("每日流程完成。");
            Ok(0)
        }
        Outcome::NeedsBinding(message) => {
            println!("需要重新綁定：{message}");
            Ok(3)
        }
        Outcome::Failed(message) => {
            println!("停止：{message}");
            Ok(1)
        }
    }
}
