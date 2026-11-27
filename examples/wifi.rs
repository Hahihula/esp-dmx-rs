//! Control the fixture from a web page served by the ESP over Wi-Fi.
//!
//! On first boot the device asks for Wi-Fi credentials on the serial console
//! (pick a network, type the password); they are checked by connecting and
//! saved to flash. Later boots connect straight away. Hold the BOOT button
//! for 3 s while powering up to enter new credentials.
//!
//! Once connected the serial log prints the IP address: open
//! `http://<ip>/` in any browser on the same network.
//!
//!   cargo run --release --example wifi
//!
//! HTTP API:
//!   GET  /            control page
//!   GET  /api/state   fixture description and current values (JSON)
//!   POST /api/channels  body "v1,v2,..." sets the leading fixture channels
#![no_std]
#![no_main]

mod common;

use core::fmt::Write as _;

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources, tcp::TcpSocket};
use embassy_time::{Duration, Timer};
use embedded_io_async::Write as _;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    gpio::{Input, InputConfig, Pull},
    rng::Rng,
    timer::timg::TimerGroup,
    usb::usb_serial_jtag::UsbSerialJtag,
};
use esp_hal_provisioning::{
    cli::Cli,
    store, trigger,
    wifi::{self, WifiConfig},
};
use esp_radio::wifi::{Interface, WifiController};
use log::{info, warn};
use static_cell::StaticCell;

extern crate alloc;

esp_bootloader_esp_idf::esp_app_desc!();

const HTTP_WORKERS: usize = 3;
const PAGE: &[u8] = include_bytes!("../web/wifi.html");

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 32 * 1024);

    let timg0 = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timg0.timer0, p.FROM_CPU_INTR0);

    // DMX runs from the start; the fixture stays dark until someone connects.
    common::start_dmx(&spawner, p.UART1, p.GPIO4, p.GPIO5, p.GPIO8);

    // --- Wi-Fi provisioning ---------------------------------------------
    let mut boot = Input::new(p.GPIO9, InputConfig::default().with_pull(Pull::Up));
    let force = trigger::button_held(&mut boot, true, Duration::from_secs(3)).await;
    if force {
        info!("[wifi] BOOT held: asking for new credentials");
    }

    let mut controller = WifiController::new(p.WIFI, Default::default()).expect("Wi-Fi init");
    let mut store = store::nvs_store(p.FLASH).expect("nvs partition");
    let console = UsbSerialJtag::new(p.USB_DEVICE).into_async();
    let config = WifiConfig {
        force,
        ..Default::default()
    };
    let creds = wifi::provision(&mut controller, &mut store, &mut Cli::new(console), &config)
        .await
        .expect("Wi-Fi provisioning");
    info!("[wifi] connected to '{}'", creds.ssid);

    // --- Network stack ----------------------------------------------------
    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;
    static RESOURCES: StaticCell<StackResources<{ HTTP_WORKERS + 2 }>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        Interface::station(),
        embassy_net::Config::dhcpv4(Default::default()),
        RESOURCES.init(StackResources::new()),
        seed,
    );
    spawner.spawn(net_task(runner).unwrap());
    for id in 0..HTTP_WORKERS {
        spawner.spawn(http_task(stack, id).unwrap());
    }

    stack.wait_config_up().await;
    if let Some(cfg) = stack.config_v4() {
        info!("[http] open http://{}/", cfg.address.address());
    }

    // --- Keep the connection alive ---------------------------------------
    loop {
        Timer::after_secs(5).await;
        if !controller.is_connected() {
            warn!("[wifi] connection lost, reconnecting");
            if let Err(e) = wifi::connect(&mut controller, &creds, Duration::from_secs(15)).await {
                warn!("[wifi] {}", e.0);
            }
        }
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

// ---------------------------------------------------------------------------
// Minimal HTTP/1.1 server: one request per connection.
// ---------------------------------------------------------------------------

#[embassy_executor::task(pool_size = HTTP_WORKERS)]
async fn http_task(stack: Stack<'static>, id: usize) {
    let mut rx = [0u8; 1024];
    let mut tx = [0u8; 2048];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(Duration::from_secs(10)));
        if let Err(e) = socket.accept(80).await {
            warn!("[http:{}] accept: {:?}", id, e);
            continue;
        }
        if let Err(e) = handle(&mut socket).await {
            warn!("[http:{}] {:?}", id, e);
        }
        socket.close();
        let _ = socket.flush().await;
        // Give the peer a moment to read the FIN before the socket is reused.
        Timer::after_millis(20).await;
        socket.abort();
    }
}

enum Route {
    Page,
    State,
    SetChannels,
    NotFound,
}

#[derive(Debug)]
enum HttpError {
    Tcp(embassy_net::tcp::Error),
    Closed,
    TooLarge,
}

impl From<embassy_net::tcp::Error> for HttpError {
    fn from(e: embassy_net::tcp::Error) -> Self {
        HttpError::Tcp(e)
    }
}

async fn handle(socket: &mut TcpSocket<'_>) -> Result<(), HttpError> {
    let mut buf = [0u8; 1024];
    let mut len = 0;

    // Read until the end of the headers.
    let header_end = loop {
        if len == buf.len() {
            return Err(HttpError::TooLarge);
        }
        let n = socket.read(&mut buf[len..]).await?;
        if n == 0 {
            return Err(HttpError::Closed);
        }
        len += n;
        if let Some(i) = find(&buf[..len], b"\r\n\r\n") {
            break i + 4;
        }
    };

    let (route, content_length) = {
        let head = core::str::from_utf8(&buf[..header_end]).unwrap_or("");
        let mut request_line = head.lines().next().unwrap_or("").split(' ');
        let method = request_line.next().unwrap_or("");
        let path = request_line.next().unwrap_or("");
        let route = match (method, path) {
            ("GET", "/") | ("GET", "/index.html") => Route::Page,
            ("GET", "/api/state") => Route::State,
            ("POST", "/api/channels") => Route::SetChannels,
            _ => Route::NotFound,
        };
        let content_length = head
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.trim().parse::<usize>().ok())
            .unwrap_or(0);
        (route, content_length)
    };

    // Read the body (small: comma-separated channel values).
    let body_end = header_end + content_length;
    if body_end > buf.len() {
        return Err(HttpError::TooLarge);
    }
    while len < body_end {
        let n = socket.read(&mut buf[len..body_end]).await?;
        if n == 0 {
            return Err(HttpError::Closed);
        }
        len += n;
    }
    let body = &buf[header_end..body_end];

    match route {
        Route::Page => {
            respond(socket, "200 OK", "text/html; charset=utf-8", PAGE).await
        }
        Route::State => {
            let mut json = BufWriter::<2048>::new();
            let ok = common::FIXTURE
                .write_json(&mut json, &common::UNIVERSE, common::DMX_ADDRESS)
                .is_ok();
            if ok {
                respond(socket, "200 OK", "application/json", json.as_bytes()).await
            } else {
                respond(socket, "500 Internal Server Error", "text/plain", b"state too large").await
            }
        }
        Route::SetChannels => match parse_values(body) {
            Some((values, n)) => {
                common::set_fixture_values(&values[..n]);
                info!("[http] channels: {:?}", &values[..n]);
                respond(socket, "204 No Content", "text/plain", b"").await
            }
            None => respond(socket, "400 Bad Request", "text/plain", b"expected v1,v2,... (0-255)").await,
        },
        Route::NotFound => respond(socket, "404 Not Found", "text/plain", b"not found").await,
    }
}

async fn respond(
    socket: &mut TcpSocket<'_>,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> Result<(), HttpError> {
    let mut head = BufWriter::<256>::new();
    let _ = write!(
        head,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(body).await?;
    Ok(())
}

/// Parse "v1,v2,..." into fixture channel values.
fn parse_values(body: &[u8]) -> Option<([u8; common::FIXTURE.channel_count()], usize)> {
    let mut values = [0u8; common::FIXTURE.channel_count()];
    let text = core::str::from_utf8(body).ok()?.trim();
    let mut n = 0;
    for part in text.split(',') {
        if n == values.len() {
            break;
        }
        values[n] = part.trim().parse().ok()?;
        n += 1;
    }
    (n > 0).then_some((values, n))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Fixed-size `fmt::Write` buffer.
struct BufWriter<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> BufWriter<N> {
    fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl<const N: usize> core::fmt::Write for BufWriter<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let end = self.len + bytes.len();
        if end > N {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}
