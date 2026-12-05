//! The commands that start the proxy and the web page.

use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use tokio::net::TcpListener;

use crate::autostart;
use crate::container::{NO_AUTOSTART, Place};
use crate::meter::{self, Source};
use crate::models::Cache;
use crate::paths::{config_dir, data_dir};
use crate::ports::{self, Override, PROXY_PORT_VAR, UI_PORT_VAR, effective, local_url};
use crate::price::Prices;
use crate::providers::Store;
use crate::serve::{self, LocalBackend, LocalSource};
use crate::settings::{Settings, SettingsError, settings_path};
use crate::setup::{self, Agent};
use crate::ui::{self, Machine, RunInfo};
use crate::update;

mod keep;
pub mod nudge;
pub mod telemetry;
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
fn setup_url(url: Option<String>) -> Result<String> {
    if let Some(url) = url {
        return Ok(url);
    }
    let port = match port_override(None, PROXY_PORT_VAR)? {
        Some(over) => over.port,
        None => load_settings(&settings_file()?)?.port,
    };
    Ok(local_url(port))
}

/// `setup`: connects or removes an agent, and returns a message for the user. In a container,
/// it changes only a file in a mounted directory.
pub fn setup_agent(agent: Agent, url: Option<String>, remove: bool) -> Result<String> {
    let place = Place::detect()?;
    setup::run(agent, &setup_url(url)?, remove, &place)
}

/// `setup opencode --provider`: adds a saved provider to the opencode config, or removes the block
/// that Beaver added.
pub fn setup_provider(agent: Agent, id: &str, url: Option<String>, remove: bool) -> Result<String> {
    if agent != Agent::Opencode {
        bail!("--provider works only with opencode");
    }
    let place = Place::detect()?;
    let (config, data) = config_dir().zip(data_dir()).ok_or_else(|| {
        anyhow!("cannot find the config and data directories: set HOME (APPDATA on Windows)")
    })?;
    let store = Store::from_env(&config, &data);
    let file = store
        .read()
        .context("cannot read the saved providers")?
        .unwrap_or_default();
    let lists = Cache::read(&store.models_path()).context("cannot read the model lists")?;
    setup::run_provider(id, &setup_url(url)?, remove, &file, &lists, &place)
}

/// `autostart`: turns the start at login on or off. A container refuses it.
pub fn set_autostart(on: bool) -> Result<String> {
    if Place::detect()?.is_container() {
        bail!(NO_AUTOSTART);
    }
    autostart::set(on)
}

/// The setting `update.auto`. A missing file means on. A file that Beaver cannot read or check
/// means off: fail closed.
pub(crate) fn auto_update_setting() -> bool {
    match settings_file() {
        Ok(path) => auto_from(Settings::read(&path)),
        Err(_) => true,
    }
}

fn auto_from(read: Result<Option<Settings>, SettingsError>) -> bool {
    match read {
        Ok(None) => true,
        Ok(Some(settings)) => settings.update.auto,
        Err(_) => false,
    }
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
/// the port of the settings. That port is on `127.0.0.1`, or on `0.0.0.0` in a container.
pub async fn serve(
    listen: Option<String>,
    profile: Option<PathBuf>,
    local_url: Option<String>,
    local_model: Option<String>,
) -> Result<()> {
    let place = Place::detect()?;
    let local = local_source(local_url, local_model)?;
    let listen = match listen {
        Some(listen) => listen,
        None => place.listen(match port_override(None, PROXY_PORT_VAR)? {
            Some(over) => over.port,
            None => load_settings(&settings_file()?)?.port,
        }),
    };
    telemetry::ask_first_start(&settings_file()?);
    keep::spawn_history_save();
    telemetry::spawn_report();
    update::spawn_auto(auto_update_setting(), &place);
    serve::run(&listen, profile, local, place.is_container()).await
}

/// The log directories of the page. With none, the page shows only the saved hours.
fn page_source() -> Source {
    let data = data_dir();
    let prices = data.as_deref().map_or_else(Prices::default, Prices::load);
    let source = Source::new(meter::default_dirs(), prices);
    let source = match data {
        Some(data) => source
            .with_history(meter::history_path(&data))
            .with_nudges(data),
        None => source,
    };
    match meter::home_dir() {
        Some(home) => source.with_mcp_home(home),
        None => source,
    }
}

/// `beaver ui`: runs the web page alone. The address is `listen`, else the port of
/// `BEAVER_UI_PORT`, else the port of the settings.
pub async fn page(listen: Option<String>, browser: bool) -> Result<()> {
    let place = Place::detect()?;
    let path = settings_file()?;
    // The page starts also with a file that is not valid, so that the user can replace it.
    let settings = Settings::load(&path).unwrap_or_default();
    let proxy_override = port_override(None, PROXY_PORT_VAR)?;
    let (listener, ui_override) = match listen {
        Some(listen) => {
            let listener = ui::bind(&listen, "--listen", &place).await?;
            let port = listener
                .local_addr()
                .context("cannot read the address")?
                .port();
            (listener, ports::override_of(Some(port), UI_PORT_VAR, None)?)
        }
        None => {
            let over = port_override(None, UI_PORT_VAR)?;
            let listen = place.listen(effective(over, settings.ui_port));
            (ui::bind(&listen, "--listen", &place).await?, over)
        }
    };
    let run = RunInfo {
        own_port: None,
        start_port: effective(proxy_override, settings.port),
        proxy_override,
        ui_override,
    };
    // A container has no browser.
    let browser = browser && !place.is_container();
    update::spawn_auto(auto_from(Settings::read(&path)), &place);
    telemetry::ask_first_start(&path);
    let machine = Machine::system(path, place);
    ui::serve(listener, browser, page_source(), machine, run).await
}

/// What is at the port of the proxy.
#[derive(Debug)]
enum Port {
    Free(TcpListener),
    /// A Beaver proxy runs there already.
    Beaver,
}

async fn claim(port: u16, place: &Place) -> Result<Port> {
    let listen = place.listen(port);
    let error = match TcpListener::bind(&listen).await {
        Ok(listener) => return Ok(Port::Free(listener)),
        Err(error) => error,
    };
    if error.kind() == io::ErrorKind::AddrInUse && serve::healthy(port).await {
        return Ok(Port::Beaver);
    }
    Err(error)
        .with_context(|| format!("cannot listen on {listen}: stop the program that uses the port"))
}

/// `beaver`: runs the proxy and the web page. The program stops when one of them stops. `port`
/// and `ui_port` are the flags of the command line.
pub async fn start(port: Option<u16>, ui_port: Option<u16>, browser: bool) -> Result<()> {
    let place = Place::detect()?;
    let container = place.is_container();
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
    let proxy = match claim(port, &place).await? {
        Port::Free(listener) => Some((listener, serve::prepare(None, local, port)?)),
        Port::Beaver => None,
    };
    let page = ui::bind(&place.listen(ui_port), "--ui-port", &place).await?;
    let run = RunInfo {
        own_port: proxy.is_some().then_some(port),
        start_port: port,
        proxy_override,
        ui_override,
    };
    // A container has no browser.
    let browser = browser && !container;
    update::spawn_auto(settings.update.auto, &place);
    telemetry::ask_first_start(&path);
    let machine = Machine::system(path, place);
    let page = ui::serve(page, browser, page_source(), machine, run);
    let Some((listener, router)) = proxy else {
        println!(
            "A Beaver proxy already runs on port {port}. This process starts only the web page."
        );
        return page.await;
    };
    // Only the process that runs the proxy saves the hours.
    keep::spawn_history_save();
    telemetry::spawn_report();
    tokio::select! {
        result = serve::run_on(listener, router, container) => result,
        result = page => result,
    }
}
