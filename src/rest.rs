use std::fmt;
use std::net::{SocketAddr, ToSocketAddrs};

use async_http::{ClientConfig, Header, Method, Request, Response, Url, connect_any};
use async_ssl::Roots;
use async_unix::Handle;
use fixed::{Fixed, Rounding};
use jsonaf::OfJson;
use venue::{InstrumentId, Px, Right, Symbol, VenueId};

use crate::credentials::Credentials;
use crate::feed::Listing;

pub const HOST: &str = "api.upstox.com";
const AUTHORIZE: &str = "/v3/feed/market-data-feed/authorize";
const SEARCH: &str = "/v2/instruments/search";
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
}

impl Contract {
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
            Ok(Contract {
                segment: r.segment,
                key,
                symbol: r.trading_symbol,
                tick,
                underlying: r.underlying_symbol,
                right,
                strike: r.strike_price,
                expiry: r.expiry,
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
        if !expiry
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("options: {expiry}: not an expiry"));
        }
        let target = format!(
            "{SEARCH}?query={}&exchanges={exchange}&segments=FO&instrument_types=CE,PE&expiry={expiry}&atm_offset=0&records=30",
            escaped("options", underlying)?
        );
        let body = self
            .get(&target)
            .await
            .map_err(|e| format!("options: {e}"))?;
        parse_options(&body)
    }
}
