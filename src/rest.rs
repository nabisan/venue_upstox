use std::fmt;
use std::net::{SocketAddr, ToSocketAddrs};
use std::rc::Rc;

use async_http::{ClientConfig, Header, Method, Request, Response, Url, connect_any};
use async_ssl::Roots;
use async_unix::Handle;
use fixed::{Fixed, Rounding};
use jsonaf::{Json, OfJson};
use time_ns::Time;
use venue::shell::Fetch;
use venue::{
    Amount, Answer, Instrument, InstrumentId, InstrumentKind, Margin, Px, Qty, Right, Symbol,
    Value, VenueId,
};

use crate::credentials::Credentials;
use crate::feed::Listing;

pub const HOST: &str = "api.upstox.com";
const AUTHORIZE: &str = "/v3/feed/market-data-feed/authorize";
const SEARCH: &str = "/v2/instruments/search";
const CANDLES: &str = "/v3/historical-candle";
const CURRENCY: &str = "INR";
const NAME: &str = "ATM";
const IST: i64 = 19_800;
const PAISE: i64 = 100;

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct Envelope<T> {
    status: String,
    data: T,
}

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct Redirect {
    authorized_redirect_uri: String,
}

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct Row {
    segment: String,
    instrument_key: String,
    trading_symbol: String,
    tick_size: Px,
}

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct OptionRow {
    segment: String,
    instrument_key: String,
    trading_symbol: String,
    tick_size: Px,
    instrument_type: String,
    underlying_symbol: String,
    strike_price: Px,
    expiry: String,
    lot_size: Qty,
}

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct Failure {
    errors: Vec<Problem>,
}

#[derive(OfJson)]
#[json(allow_extra_fields)]
struct Problem {
    #[json(rename = "errorCode", option)]
    code: Option<String>,
    #[json(option)]
    message: Option<String>,
}

pub struct Authorized(async_websocket::Url);

impl Authorized {
    pub fn url(&self) -> &async_websocket::Url {
        &self.0
    }
}

impl fmt::Debug for Authorized {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Authorized(<secret>)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub segment: String,
    pub key: String,
    pub symbol: String,
    pub tick: Px,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    pub segment: String,
    pub key: String,
    pub symbol: String,
    pub tick: Px,
    pub underlying: String,
    pub right: Right,
    pub strike: Px,
    pub expiry: String,
    pub lot: Qty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candle {
    pub start: Time,
    pub open: Px,
    pub high: Px,
    pub low: Px,
    pub close: Px,
    pub volume: i64,
}

impl Contract {
    pub fn instrument(&self, venue: VenueId) -> Result<Instrument, String> {
        let symbol = |s: &str| Symbol::new(s).ok_or_else(|| format!("{s}: not a symbol"));
        let currency = symbol(CURRENCY)?;
        Ok(Instrument {
            id: InstrumentId {
                venue,
                symbol: symbol(&self.symbol)?,
            },
            kind: InstrumentKind::Option {
                strike: self.strike,
                right: self.right,
            },
            tick: self.tick,
            lot: self.lot,
            min_qty: self.lot,
            value: Value::Linear(Amount::lit("1")),
            margin: Margin::Premium,
            base: symbol(&self.underlying)?,
            quote: currency,
            settle: currency,
            expiry: None,
        })
    }

    pub fn listing(&self, venue: VenueId) -> Result<Listing, String> {
        Ok(Listing {
            id: InstrumentId {
                venue,
                symbol: Symbol::new(&self.symbol)
                    .ok_or_else(|| format!("{}: not a symbol", self.symbol))?,
            },
            key: self.key.clone(),
            tick: self.tick,
        })
    }
}

pub fn failure(status: u16, body: &str) -> String {
    let parts: Vec<String> = jsonaf::from_str::<Failure>(body)
        .map(|f| f.errors)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| match (p.code, p.message) {
            (Some(c), Some(m)) => Some(format!("{c}: {m}")),
            (Some(x), None) | (None, Some(x)) => Some(x),
            (None, None) => None,
        })
        .collect();
    if parts.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status}, {}", parts.join(", "))
    }
}

pub fn parse_authorize(body: &str) -> Result<Authorized, String> {
    let e = jsonaf::from_str::<Envelope<Redirect>>(body)
        .map_err(|_| "authorize: unexpected response".to_owned())?;
    if e.status != "success" {
        return Err(format!("authorize: status {}", e.status));
    }
    async_websocket::Url::parse(&e.data.authorized_redirect_uri)
        .map(Authorized)
        .map_err(|_| "authorize: redirect is not a websocket url".to_owned())
}

fn rupees(paise: Px) -> Option<Px> {
    let hundred = Fixed::<0>::from_int(PAISE)?;
    paise
        .div::<0, 9>(hundred, Rounding::Nearest)
        .filter(|t| t.is_positive())
}

pub fn parse_options(body: &str) -> Result<Vec<Contract>, String> {
    let e =
        jsonaf::from_str::<Envelope<Vec<OptionRow>>>(body).map_err(|e| format!("options: {e}"))?;
    if e.status != "success" {
        return Err(format!("options: status {}", e.status));
    }
    e.data
        .into_iter()
        .map(|r| {
            let key = r.instrument_key;
            let tick = rupees(r.tick_size)
                .ok_or_else(|| format!("options: {key}: tick_size not positive"))?;
            let right = match r.instrument_type.as_str() {
                "CE" => Right::Call,
                "PE" => Right::Put,
                other => return Err(format!("options: {key}: instrument_type {other}")),
            };
            if !r.strike_price.is_positive() {
                return Err(format!("options: {key}: strike_price not positive"));
            }
            if !r.lot_size.is_positive() {
                return Err(format!("options: {key}: lot_size not positive"));
            }
            Ok(Contract {
                segment: r.segment,
                key,
                symbol: r.trading_symbol,
                tick,
                underlying: r.underlying_symbol,
                right,
                strike: r.strike_price,
                expiry: r.expiry,
                lot: r.lot_size,
            })
        })
        .collect()
}

pub fn atm<'a>(
    found: &'a [Contract],
    segment: &str,
    underlying: &str,
) -> Result<(&'a Contract, &'a Contract), String> {
    let one = |right: Right, name: &str| {
        let mut hits = found
            .iter()
            .filter(|c| c.segment == segment && c.underlying == underlying && c.right == right);
        let hit = hits
            .next()
            .ok_or_else(|| format!("{segment} {underlying}: no {name}"))?;
        if hits.next().is_some() {
            return Err(format!("{segment} {underlying}: more than one {name}"));
        }
        Ok(hit)
    };
    let (call, put) = (one(Right::Call, "call")?, one(Right::Put, "put")?);
    if call.strike != put.strike || call.expiry != put.expiry {
        return Err(format!(
            "{segment} {underlying}: call and put differ in strike or expiry"
        ));
    }
    Ok((call, put))
}

pub fn atm_id(venue: VenueId, underlying: &str, right: Right) -> Option<InstrumentId> {
    let suffix = match right {
        Right::Call => "CE",
        Right::Put => "PE",
    };
    let plain = !underlying.is_empty() && !underlying.contains(char::is_whitespace);
    let symbol = Symbol::new(&format!("{underlying} {NAME} {suffix}")).filter(|_| plain)?;
    Some(InstrumentId { venue, symbol })
}

pub fn atm_name(id: &InstrumentId) -> Option<(&str, Right)> {
    let mut words = id.symbol.as_str().split(' ');
    let (underlying, name, suffix) = (words.next()?, words.next()?, words.next()?);
    let right = match suffix {
        "CE" => Right::Call,
        "PE" => Right::Put,
        _ => return None,
    };
    (name == NAME && !underlying.is_empty() && words.next().is_none())
        .then_some((underlying, right))
}

pub fn options_target(underlying: &str, exchange: &str, expiry: &str) -> Result<String, String> {
    if !expiry
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("options: {expiry}: not an expiry"));
    }
    Ok(format!(
        "{SEARCH}?query={}&exchanges={exchange}&segments=FO&instrument_types=CE,PE&expiry={expiry}&atm_offset=0&records=30",
        escaped("options", underlying)?
    ))
}

fn digits(s: &str, at: usize, n: usize) -> Option<i64> {
    let part = s.get(at..at + n)?;
    part.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| part.parse().ok())?
}

fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let within = year.rem_euclid(400);
    let ordinal = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + within * 365 + within / 4 - within / 100 + ordinal - 719_468
}

fn ist(stamp: &str) -> Option<Time> {
    let marks = [
        (4, "-"),
        (7, "-"),
        (10, "T"),
        (13, ":"),
        (16, ":"),
        (19, "+05:30"),
    ];
    let shape = stamp.len() == 25
        && marks
            .iter()
            .all(|&(at, m)| stamp.get(at..at + m.len()) == Some(m));
    if !shape {
        return None;
    }
    let (year, month, day) = (
        digits(stamp, 0, 4)?,
        digits(stamp, 5, 2)?,
        digits(stamp, 8, 2)?,
    );
    let (hour, minute, second) = (
        digits(stamp, 11, 2)?,
        digits(stamp, 14, 2)?,
        digits(stamp, 17, 2)?,
    );
    let clock = hour <= 23 && minute <= 59 && second <= 59;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !clock {
        return None;
    }
    let secs = days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - IST;
    secs.checked_mul(1_000_000_000).map(Time::from_unix_ns)
}

fn field<'a>(j: &'a Json, name: &str) -> Option<&'a Json> {
    match j {
        Json::Object(fields) => fields.iter().find(|(k, _)| k == name).map(|(_, v)| v),
        _ => None,
    }
}

fn price(j: Option<&Json>) -> Option<Px> {
    match j {
        Some(Json::Number(n)) => Px::parse(n).ok().filter(|p| p.is_positive()),
        _ => None,
    }
}

fn candle(row: &Json) -> Result<Candle, String> {
    let Json::Array(c) = row else {
        return Err("not an array".into());
    };
    let (Some(Json::String(stamp)), Some(Json::Number(volume))) = (c.first(), c.get(5)) else {
        return Err("timestamp or volume missing".into());
    };
    let start = ist(stamp).ok_or_else(|| format!("timestamp {stamp}"))?;
    let prices = [
        price(c.get(1)),
        price(c.get(2)),
        price(c.get(3)),
        price(c.get(4)),
    ];
    let [Some(open), Some(high), Some(low), Some(close)] = prices else {
        return Err("price not a positive number".into());
    };
    if open > high || open < low || close > high || close < low {
        return Err("high and low do not hold the rest".into());
    }
    let volume = volume
        .parse::<i64>()
        .map_err(|_| format!("volume {volume}"))?;
    Ok(Candle {
        start,
        open,
        high,
        low,
        close,
        volume,
    })
}

pub fn parse_candles(body: &str) -> Result<Vec<Candle>, String> {
    let root = Json::parse(body).map_err(|e| format!("candles: {e}"))?;
    match field(&root, "status") {
        Some(Json::String(s)) if s == "success" => {}
        Some(Json::String(s)) => return Err(format!("candles: status {s}")),
        _ => return Err("candles: no status".into()),
    }
    let Some(Json::Array(rows)) = field(&root, "data").and_then(|d| field(d, "candles")) else {
        return Err("candles: no data.candles".into());
    };
    let mut out = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        out.push(candle(row).map_err(|e| format!("candles: row {i}: {e}"))?);
    }
    out.sort_by_key(|c| c.start);
    Ok(out)
}

pub fn parse_search(body: &str) -> Result<Vec<Found>, String> {
    let e = jsonaf::from_str::<Envelope<Vec<Row>>>(body).map_err(|e| format!("search: {e}"))?;
    if e.status != "success" {
        return Err(format!("search: status {}", e.status));
    }
    e.data
        .into_iter()
        .map(|r| {
            let tick = rupees(r.tick_size)
                .ok_or_else(|| format!("search: {}: tick_size not positive", r.instrument_key))?;
            Ok(Found {
                segment: r.segment,
                key: r.instrument_key,
                symbol: r.trading_symbol,
                tick,
            })
        })
        .collect()
}

fn escaped(what: &str, query: &str) -> Result<String, String> {
    if !query
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'&')
    {
        return Err(format!(
            "{what}: {query}: only letters, digits, - and & are supported"
        ));
    }
    Ok(query.replace('&', "%26"))
}

pub fn listing(
    found: &[Found],
    segment: &str,
    symbol: &str,
    venue: VenueId,
) -> Result<Listing, String> {
    let mut hits = found
        .iter()
        .filter(|f| f.segment == segment && f.symbol == symbol);
    let hit = hits
        .next()
        .ok_or_else(|| format!("{segment} {symbol}: not found"))?;
    if hits.next().is_some() {
        return Err(format!("{segment} {symbol}: more than one instrument"));
    }
    Ok(Listing {
        id: InstrumentId {
            venue,
            symbol: Symbol::new(symbol).ok_or_else(|| format!("{symbol}: not a symbol"))?,
        },
        key: hit.key.clone(),
        tick: hit.tick,
    })
}

pub struct Api {
    h: Handle,
    url: Url,
    addrs: Vec<SocketAddr>,
    cfg: ClientConfig,
}

impl fmt::Debug for Api {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Api")
            .field("host", &self.url.host)
            .field("addrs", &self.addrs)
            .finish_non_exhaustive()
    }
}

impl Api {
    pub fn new(h: &Handle, c: &Credentials, roots: &Roots) -> Result<Api, String> {
        let url = Url::parse(&format!("https://{HOST}")).map_err(|e| e.to_string())?;
        let addrs: Vec<SocketAddr> = (HOST, url.port)
            .to_socket_addrs()
            .map_err(|e| format!("resolve {HOST}: {e}"))?
            .collect();
        let mut cfg = ClientConfig::new(roots).map_err(|e| e.to_string())?;
        cfg.headers.push(Header::new("Accept", "application/json"));
        cfg.headers.push(Header::secret(
            "Authorization",
            &format!("Bearer {}", c.token.expose()),
        ));
        Ok(Api {
            h: h.clone(),
            url,
            addrs,
            cfg,
        })
    }

    async fn get(&self, target: &str) -> Result<String, String> {
        let (mut c, _) = connect_any(&self.h, &self.addrs, &self.url, &self.cfg)
            .await
            .map_err(|e| e.to_string())?;
        let mut resp = Response::new();
        let r = c
            .request(&Request::new(Method::Get, target), &mut resp)
            .await;
        let _ = c.close().await;
        r.map_err(|e| e.to_string())?;
        let body = String::from_utf8(resp.body)
            .map_err(|_| format!("HTTP {}: body is not utf-8", resp.status))?;
        if resp.status != 200 {
            return Err(failure(resp.status, &body));
        }
        Ok(body)
    }

    pub async fn authorize(&self) -> Result<Authorized, String> {
        let body = self
            .get(AUTHORIZE)
            .await
            .map_err(|e| format!("authorize: {e}"))?;
        parse_authorize(&body)
    }

    pub async fn search(
        &self,
        query: &str,
        exchange: &str,
        segment: &str,
    ) -> Result<Vec<Found>, String> {
        let target = format!(
            "{SEARCH}?query={}&exchanges={exchange}&segments={segment}&records=30",
            escaped("search", query)?
        );
        let body = self
            .get(&target)
            .await
            .map_err(|e| format!("search: {e}"))?;
        parse_search(&body)
    }

    pub async fn options(
        &self,
        underlying: &str,
        exchange: &str,
        expiry: &str,
    ) -> Result<Vec<Contract>, String> {
        let target = options_target(underlying, exchange, expiry)?;
        let body = self
            .get(&target)
            .await
            .map_err(|e| format!("options: {e}"))?;
        parse_options(&body)
    }

    pub async fn candles(
        &self,
        key: &str,
        minutes: u32,
        from: &str,
        to: &str,
    ) -> Result<Vec<Candle>, String> {
        let date = |d: &str| d.len() == 10 && d.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        if !date(from) || !date(to) {
            return Err(format!("candles: {from} to {to}: not dates"));
        }
        let target = format!("{CANDLES}/{}/minutes/{minutes}/{to}/{from}", keyed(key)?);
        let body = self
            .get(&target)
            .await
            .map_err(|e| format!("candles: {e}"))?;
        parse_candles(&body)
    }

    pub async fn today(&self, key: &str, minutes: u32) -> Result<Vec<Candle>, String> {
        let target = format!("{CANDLES}/intraday/{}/minutes/{minutes}", keyed(key)?);
        let body = self
            .get(&target)
            .await
            .map_err(|e| format!("candles: {e}"))?;
        parse_candles(&body)
    }

    async fn answer(&self, method: Method, target: &str, body: &[u8]) -> Answer {
        let Ok((mut c, _)) = connect_any(&self.h, &self.addrs, &self.url, &self.cfg).await else {
            return Answer::Lost { sent: false };
        };
        let mut request = Request::new(method, target);
        request.body = body;
        let mut resp = Response::new();
        let r = c.request(&request, &mut resp).await;
        let _ = c.close().await;
        match r {
            Ok(()) => Answer::Response {
                status: resp.status,
                body: resp.body,
            },
            Err(_) => Answer::Lost { sent: true },
        }
    }
}

fn keyed(key: &str) -> Result<String, String> {
    let fine = |b: u8| b.is_ascii_alphanumeric() || b == b'|' || b == b'_';
    if key.is_empty() || !key.bytes().all(fine) {
        return Err(format!("candles: {key}: not an instrument key"));
    }
    Ok(key.replace('|', "%7C"))
}

#[derive(Clone, Debug)]
pub struct Fetcher(pub Rc<Api>);

impl Fetch for Fetcher {
    fn fetch(&self, r: venue::Request) -> impl Future<Output = Answer> + 'static {
        let api = Rc::clone(&self.0);
        async move {
            let method = match r.method {
                venue::Method::Get => Method::Get,
                venue::Method::Post => Method::Post,
                venue::Method::Put => Method::Put,
                venue::Method::Delete => Method::Delete,
            };
            api.answer(method, &r.target, &r.body).await
        }
    }
}
