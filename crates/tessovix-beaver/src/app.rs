//! The commands that start the proxy and the web page.

use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use tokio::net::TcpListener;

use crate::meter::{self, Source};
use crate::paths::{config_dir, data_dir};
use crate::ports::{
    self, Override, PROXY_PORT_VAR, UI_PORT_VAR, effective, local_listen, local_url,
};
use crate::price::Prices;
use crate::serve::{self, LocalBackend, LocalSource};
use crate::settings::{Settings, settings_path};
use crate::ui::{self, Machine, RunInfo};

#[cfg(test)]
mod tests;

const URL_VAR: &str = "BEAVER_LOCAL_URL";
const MODEL_VAR: &str = "BEAVER_LOCAL_MODEL";

/// Location of the settings file of this user.
pub fn settings_file() -> Result<PathBuf> {
    let dir = config_dir().ok_or_else(|| {
        anyhow!("cannot find config dir: set XDG_CONFIG_HOME or HOME (APPDATA on Windows)")
    })?;
    Ok(settings_path(&dir))
}

fn load_settings(path: &std::path::Path) -> Result<Settings> {
    Settings::load(path).with_context(|| {
        format!(
            "cannot use {}: repair it, or save new settings in `beaver ui`",
            path.display()
        )
    })
}

/// The value of one port variable. A value that is not text counts as a bad value.
fn port_override(flag: Option<u16>, var: &'static str) -> Result<Option<Override>> {
    let env = std::env::var_os(var).map(|v| v.to_string_lossy().into_owned());
    Ok(ports::override_of(flag, var, env)?)
}

/// The proxy URL for the agents: `url`, else the URL of the port in `BEAVER_PORT`, else of the
/// port in the settings.
pub fn setup_url(url: Option<String>) -> Result<String> {
    if let Some(url) = url {
        return Ok(url);
    }
    let port = match port_override(None, PROXY_PORT_VAR)? {
        Some(over) => over.port,
        None => load_settings(&settings_file()?)?.port,
    };
    Ok(local_url(port))
}

/// The local model of the proxy: the flags fix it; without flags, the settings file gives it.
fn local_source(url: Option<String>, model: Option<String>) -> Result<LocalSource> {
    if url.is_some() != model.is_some() {
        bail!("set both {URL_VAR} and {MODEL_VAR}, or none of them");
    }
    Ok(match LocalBackend::from_settings(url, model)? {
        Some(local) => LocalSource::Fixed(Some(local)),
        None => LocalSource::File(settings_file()?),
    })
}

/// `serve`: runs the proxy alone. The address is `listen`, else the port of `BEAVER_PORT`, else
/// the port of the settings.
pub async fn serve(
    listen: Option<String>,
    profile: Option<PathBuf>,
    local_url: Option<String>,
    local_model: Option<String>,
) -> Result<()> {
    let local = local_source(local_url, local_model)?;
    let listen = match listen {
        Some(listen) => listen,
        None => local_listen(match port_override(None, PROXY_PORT_VAR)? {
            Some(over) => over.port,
            None => load_settings(&settings_file()?)?.port,
        }),
    };
    serve::run(&listen, profile, local).await
}

/// The log directories of the page. With none, the report is empty and the page still works.
fn page_source() -> Source {
    let prices = data_dir().map_or_else(Prices::default, |d| Prices::load(&d));
    Source::new(meter::default_dirs(), prices)
}

/// `beaver ui`: runs the web page alone. The address is `listen`, else the port of
/// `BEAVER_UI_PORT`, else the port of the settings.
pub async fn page(listen: Option<String>, browser: bool) -> Result<()> {
    let path = settings_file()?;
    // The page starts also with a file that is not valid, so that the user can replace it.
    let settings = Settings::load(&path).unwrap_or_default();
    let proxy_override = port_override(None, PROXY_PORT_VAR)?;
    let (listener, ui_override) = match listen {
        Some(listen) => {
            let listener = ui::bind(&listen, "--listen").await?;
            let port = listener
                .local_addr()
                .context("cannot read the address")?
                .port();
            (listener, ports::override_of(Some(port), UI_PORT_VAR, None)?)
        }
        None => {
            let over = port_override(None, UI_PORT_VAR)?;
            let listen = local_listen(effective(over, settings.ui_port));
            (ui::bind(&listen, "--listen").await?, over)
        }
    };
    let run = RunInfo {
        own_port: None,
        start_port: effective(proxy_override, settings.port),
        proxy_override,
        ui_override,
    };
    let machine = Machine::system(path);
    ui::serve(listener, browser, page_source(), machine, run).await
}

/// What is at the port of the proxy.
#[derive(Debug)]
enum Port {
    Free(TcpListener),
    /// A Beaver proxy runs there already.
    Beaver,
}

async fn claim(port: u16) -> Result<Port> {
    let error = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => return Ok(Port::Free(listener)),
        Err(error) => error,
    };
    if error.kind() == io::ErrorKind::AddrInUse && serve::healthy(port).await {
        return Ok(Port::Beaver);
    }
    Err(error).with_context(|| {
        format!("cannot listen on 127.0.0.1:{port}: stop the program that uses the port")
    })
}

/// `beaver`: runs the proxy and the web page. The program stops when one of them stops. `port`
/// and `ui_port` are the flags of the command line.
pub async fn start(port: Option<u16>, ui_port: Option<u16>, browser: bool) -> Result<()> {
    let path = settings_file()?;
    let settings = load_settings(&path)?;
    let proxy_override = port_override(port, PROXY_PORT_VAR)?;
    let ui_override = port_override(ui_port, UI_PORT_VAR)?;
    let port = effective(proxy_override, settings.port);
    let ui_port = effective(ui_override, settings.ui_port);
    if port == ui_port {
        bail!("the web page and the proxy cannot use the same port {port}");
    }
    let env = |name: &str| std::env::var(name).ok();
    let local = local_source(env(URL_VAR), env(MODEL_VAR))?;
    let proxy = match claim(port).await? {
        Port::Free(listener) => Some((listener, serve::prepare(None, local)?)),
        Port::Beaver => None,
    };
    let page = ui::bind(&local_listen(ui_port), "--ui-port").await?;
    let run = RunInfo {
        own_port: proxy.is_some().then_some(port),
        start_port: port,
        proxy_override,
        ui_override,
    };
    let page = ui::serve(page, browser, page_source(), Machine::system(path), run);
    let Some((listener, router)) = proxy else {
        println!(
            "A Beaver proxy already runs on port {port}. This process starts only the web page."
        );
        return page.await;
    };
    tokio::select! {
        result = serve::run_on(listener, router) => result,
        result = page => result,
    }
}
