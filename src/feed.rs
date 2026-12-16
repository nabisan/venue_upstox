use std::fmt::Write;

use fixed::Rounding;
use jsonaf::JsonOf;
use protowire::{Error, Reader};
use time_ns::{Span, Time};
use venue::{
    Adapter, Address, Amend, Caps, Chan, Command, Deny, Event, Fault, Flags, Frame, InstrumentId,
    Kinds, Level, Link, MarketEvent, Method, OrderEvent, Out, Px, Qty, Reject, Reply, Request,
    Right, Sep, SessionEvent, Side, SubKey, TradeId, Ts, Why,
};

use crate::rest::{atm, atm_name, options_target, parse_options};

pub const FEED: Chan = Chan(0);

const CHANNELS: [Chan; 1] = [FEED];

pub const CAPS: Caps = Caps {
    kinds: Kinds {
        market: false,
        ioc: false,
        fok: false,
        stop: false,
        trail: false,
    },
    flags: Flags {
        post_only: false,
        reduce_only: false,
    },
    amend: Amend::No,
    address: Address::VenueIdOnly,
    cancel_all: false,
    sep: Sep::Dash,
};

pub const MAX_KEYS: usize = 2000;

const MARKET_INFO: u64 = 2;
const NS_PER_MS: i64 = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub id: InstrumentId,
    pub key: String,
    pub tick: Px,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup {
    pub exchange: String,
    pub segment: String,
    pub expiry: String,
}

#[derive(JsonOf)]
struct Unsub<'a> {
    guid: &'a str,
    method: &'a str,
    data: Keys<'a>,
}

#[derive(JsonOf)]
struct Keys<'a> {
    #[json(rename = "instrumentKeys")]
    keys: Vec<&'a str>,
}

#[derive(JsonOf)]
struct Sub<'a> {
    guid: &'a str,
    method: &'a str,
    data: SubData<'a>,
}

#[derive(JsonOf)]
struct SubData<'a> {
    mode: &'a str,
    #[json(rename = "instrumentKeys")]
    keys: Vec<&'a str>,
}

#[derive(Debug)]
pub struct Feed {
    listings: Vec<Listing>,
    seqs: Vec<u64>,
    up: bool,
    subs: u64,
    guid: String,
    sub: String,
    asks: Vec<Level>,
    seen: Vec<Option<i64>>,
    id: String,
    live: Vec<bool>,
    lookup: Option<Lookup>,
    asked: Vec<(u64, SubKey)>,
    requests: u64,
    quiet: Option<Span>,
    heard: Option<Time>,
}

fn wire(e: Error) -> Fault {
    Fault::Protocol(match e {
        Error::Truncated => "protobuf: truncated",
        Error::Overlong => "protobuf: overlong varint",
        Error::WireType(_) => "protobuf: invalid wire type",
        Error::FieldZero => "protobuf: field number 0",
        Error::FieldRange => "protobuf: field number out of range",
        Error::Type { .. } => "protobuf: field has an unexpected wire type",
        Error::Utf8 { .. } => "protobuf: string is not utf-8",
    })
}

fn last(msg: &[u8], num: u32) -> Result<Option<&[u8]>, Fault> {
    let mut found = None;
    for f in Reader::new(msg) {
        let f = f.map_err(wire)?;
        if f.num == num {
            found = Some(f.bytes().map_err(wire)?);
        }
    }
    Ok(found)
}

fn market(feed: &[u8]) -> Result<Option<&[u8]>, Fault> {
    let Some(full) = last(feed, 2)? else {
        return Ok(None);
    };
    last(full, 1)
}

fn px(x: f64, tick: Px) -> Option<Px> {
    Px::from_f64(x, Rounding::Nearest)?.round_to(tick, Rounding::Nearest)
}

fn level(side: Side, qty: i64, price: f64, tick: Px) -> Result<Option<Level>, Fault> {
    if qty < 0 {
        return Err(Fault::Protocol("depth: negative quantity"));
    }
    if qty == 0 {
        return Ok(None);
    }
    let px = px(price, tick).ok_or(Fault::Precision)?;
    if !px.is_positive() {
        return Err(Fault::Protocol("depth: price not positive"));
    }
    let qty = Qty::from_int(qty).ok_or(Fault::Precision)?;
    Ok(Some(Level { side, px, qty }))
}

impl Feed {
    pub fn new(listings: &[Listing]) -> Result<Feed, String> {
        if listings.len() > MAX_KEYS {
            return Err(format!(
                "{} instruments, full mode allows {MAX_KEYS}",
                listings.len()
            ));
        }
        Ok(Feed {
            listings: listings.to_vec(),
            seqs: vec![0; listings.len()],
            up: false,
            subs: 0,
            guid: String::new(),
            sub: String::new(),
            asks: Vec::new(),
            seen: vec![None; listings.len()],
            id: String::new(),
            live: vec![true; listings.len()],
            lookup: None,
            asked: Vec::new(),
            requests: 0,
            quiet: None,
            heard: None,
        })
    }

    pub fn with(listings: &[Listing], lookup: Lookup) -> Result<Feed, String> {
        options_target("A", &lookup.exchange, &lookup.expiry)?;
        let mut feed = Feed::new(listings)?;
        feed.lookup = Some(lookup);
        Ok(feed)
    }

    #[must_use]
    pub fn quiet(mut self, limit: Span) -> Feed {
        self.quiet = Some(limit);
        self
    }

    pub fn listings(&self) -> &[Listing] {
        &self.listings
    }

    fn subscribe(&mut self, one: Option<usize>, out: &mut Out) {
        let keys: Vec<&str> = self
            .listings
            .iter()
            .zip(&self.live)
            .enumerate()
            .filter(|&(i, (_, &live))| one.map_or(live, |o| o == i))
            .map(|(_, (l, _))| l.key.as_str())
            .collect();
        if keys.is_empty() {
            return;
        }
        self.subs += 1;
        self.guid.clear();
        let _ = write!(self.guid, "sub-{}", self.subs);
        self.sub.clear();
        let msg = Sub {
            guid: &self.guid,
            method: "sub",
            data: SubData { mode: "full", keys },
        };
        match jsonaf::write(&msg, &mut self.sub) {
            Ok(()) => out.frames.push(FEED, Frame::Binary(self.sub.as_bytes())),
            Err(_) => out.close(
                FEED,
                Why::Fault(Fault::Protocol("subscribe: not encodable")),
            ),
        }
    }

    fn unsubscribe(&mut self, i: usize, out: &mut Out) {
        self.subs += 1;
        self.guid.clear();
        let _ = write!(self.guid, "unsub-{}", self.subs);
        self.sub.clear();
        let msg = Unsub {
            guid: &self.guid,
            method: "unsub",
            data: Keys {
                keys: vec![self.listings[i].key.as_str()],
            },
        };
        match jsonaf::write(&msg, &mut self.sub) {
            Ok(()) => out.frames.push(FEED, Frame::Binary(self.sub.as_bytes())),
            Err(_) => out.close(
                FEED,
                Why::Fault(Fault::Protocol("unsubscribe: not encodable")),
            ),
        }
    }

    fn start(&mut self, i: usize, out: &mut Out) {
        if self.live[i] {
            return;
        }
        self.live[i] = true;
        self.seen[i] = None;
        if self.up {
            self.subscribe(Some(i), out);
        }
    }

    fn gap(key: SubKey, now: Time, out: &mut Out) {
        out.emit(Event::Market(MarketEvent::Gap {
            key,
            ts: Ts::local(now),
        }));
    }

    fn want(&mut self, now: Time, key: SubKey, out: &mut Out) {
        if let Some(i) = self.listings.iter().position(|l| l.id == key.instrument) {
            self.start(i, out);
            return;
        }
        let target = self.lookup.as_ref().and_then(|l| {
            let (underlying, _) = atm_name(&key.instrument)?;
            options_target(underlying, &l.exchange, &l.expiry).ok()
        });
        let Some(target) = target else {
            Feed::gap(key, now, out);
            return;
        };
        if self.asked.iter().any(|(_, asked)| *asked == key) {
            return;
        }
        self.requests += 1;
        self.asked.push((self.requests, key));
        out.request(Request {
            id: self.requests,
            method: Method::Get,
            target,
            body: Vec::new(),
        });
    }

    fn stop(&mut self, key: &SubKey, out: &mut Out) {
        let Some(i) = self.listings.iter().position(|l| l.id == key.instrument) else {
            return;
        };
        if !self.live[i] {
            return;
        }
        self.live[i] = false;
        if self.up {
            self.unsubscribe(i, out);
        }
    }

    fn found(&mut self, key: &SubKey, reply: Reply<'_>, out: &mut Out) -> Option<()> {
        let Reply::Response { status: 200, body } = reply else {
            return None;
        };
        let lookup = self.lookup.as_ref()?;
        let (underlying, right) = atm_name(&key.instrument)?;
        let contracts = parse_options(std::str::from_utf8(body).ok()?).ok()?;
        let (call, put) = atm(&contracts, &lookup.segment, underlying).ok()?;
        let contract = match right {
            Right::Call => call,
            Right::Put => put,
        };
        let venue = key.instrument.venue;
        let (listing, instrument) = (
            contract.listing(venue).ok()?,
            contract.instrument(venue).ok()?,
        );
        let at = self.listings.iter().position(|l| l.key == listing.key);
        let i = match at {
            Some(i) if self.listings[i] == listing => i,
            Some(_) => return None,
            None if self.listings.len() == MAX_KEYS => return None,
            None if self.listings.iter().any(|l| l.id == listing.id) => return None,
            None => {
                self.listings.push(listing);
                self.seqs.push(0);
                self.seen.push(None);
                self.live.push(false);
                self.listings.len() - 1
            }
        };
        out.emit(Event::Instrument(instrument));
        self.start(i, out);
        Some(())
    }

    fn message(&mut self, now: Time, msg: &[u8], out: &mut Out) -> Result<(), Fault> {
        let (mut kind, mut venue) = (0, None);
        for f in Reader::new(msg) {
            let f = f.map_err(wire)?;
            match f.num {
                1 => kind = f.u64().map_err(wire)?,
                3 => {
                    let ms = f.i64().map_err(wire)?;
                    let ns = ms
                        .checked_mul(NS_PER_MS)
                        .filter(|_| ms >= 0)
                        .ok_or(Fault::Protocol("currentTs out of range"))?;
                    venue = Some(Time::from_unix_ns(ns));
                }
                _ => {}
            }
        }
        if kind == MARKET_INFO {
            return Ok(());
        }
        let ts = Ts { venue, recv: now };
        for f in Reader::new(msg) {
            let f = f.map_err(wire)?;
            if f.num == 2 {
                self.entry(ts, f.bytes().map_err(wire)?, out)?;
            }
        }
        Ok(())
    }

    fn entry(&mut self, ts: Ts, entry: &[u8], out: &mut Out) -> Result<(), Fault> {
        let (mut key, mut feed) = ("", &[][..]);
        for f in Reader::new(entry) {
            let f = f.map_err(wire)?;
            match f.num {
                1 => key = f.str().map_err(wire)?,
                2 => feed = f.bytes().map_err(wire)?,
                _ => {}
            }
        }
        let Some(i) = self.listings.iter().position(|l| l.key == key) else {
            return Err(Fault::Protocol("feed for an instrument not subscribed"));
        };
        if !self.live[i] {
            return Ok(());
        }
        let Some(market) = market(feed)? else {
            return Ok(());
        };
        let (mut ltpc, mut quotes) = (None, None);
        for f in Reader::new(market) {
            let f = f.map_err(wire)?;
            match f.num {
                1 => ltpc = Some(f.bytes().map_err(wire)?),
                2 => quotes = Some(f.bytes().map_err(wire)?),
                _ => {}
            }
        }
        if let Some(ltpc) = ltpc {
            self.trade(i, ts.recv, ltpc, out)?;
        }
        if let Some(quotes) = quotes {
            self.book(i, ts, quotes, out)?;
        }
        Ok(())
    }

    fn trade(&mut self, i: usize, now: Time, ltpc: &[u8], out: &mut Out) -> Result<(), Fault> {
        let (mut ltp, mut ltt, mut ltq) = (0.0, 0, 0);
        for f in Reader::new(ltpc) {
            let f = f.map_err(wire)?;
            match f.num {
                1 => ltp = f.f64().map_err(wire)?,
                2 => ltt = f.i64().map_err(wire)?,
                3 => ltq = f.i64().map_err(wire)?,
                _ => {}
            }
        }
        let ns = ltt
            .checked_mul(NS_PER_MS)
            .filter(|_| ltt >= 0)
            .ok_or(Fault::Protocol("ltt out of range"))?;
        if ltq < 0 {
            return Err(Fault::Protocol("ltpc: negative quantity"));
        }
        let before = self.seen[i];
        if before.is_some_and(|seen| ltt <= seen) {
            return Ok(());
        }
        self.seen[i] = Some(ltt);
        if before.is_none() || ltq == 0 {
            return Ok(());
        }
        let px = px(ltp, self.listings[i].tick).ok_or(Fault::Precision)?;
        if !px.is_positive() {
            return Err(Fault::Protocol("ltpc: price not positive"));
        }
        self.id.clear();
        let _ = write!(self.id, "{ltt}");
        out.emit(Event::Market(MarketEvent::Trade {
            instrument: self.listings[i].id,
            id: TradeId::new(&self.id).ok_or(Fault::Protocol("ltt out of range"))?,
            px,
            qty: Qty::from_int(ltq).ok_or(Fault::Precision)?,
            aggressor: None,
            ts: Ts {
                venue: Some(Time::from_unix_ns(ns)),
                recv: now,
            },
        }));
        Ok(())
    }

    fn book(&mut self, i: usize, ts: Ts, quotes: &[u8], out: &mut Out) -> Result<(), Fault> {
        let tick = self.listings[i].tick;
        let mut levels = Vec::new();
        self.asks.clear();
        for q in Reader::new(quotes) {
            let q = q.map_err(wire)?;
            if q.num != 1 {
                continue;
            }
            let (mut bq, mut bp, mut aq, mut ap) = (0, 0.0, 0, 0.0);
            for f in q.message().map_err(wire)? {
                let f = f.map_err(wire)?;
                match f.num {
                    1 => bq = f.i64().map_err(wire)?,
                    2 => bp = f.f64().map_err(wire)?,
                    3 => aq = f.i64().map_err(wire)?,
                    4 => ap = f.f64().map_err(wire)?,
                    _ => {}
                }
            }
            levels.extend(level(Side::Buy, bq, bp, tick)?);
            self.asks.extend(level(Side::Sell, aq, ap, tick)?);
        }
        levels.append(&mut self.asks);
        self.seqs[i] += 1;
        out.emit(Event::Market(MarketEvent::Book {
            instrument: self.listings[i].id,
            seq: self.seqs[i],
            snapshot: true,
            levels,
            ts,
        }));
        Ok(())
    }
}

impl Adapter for Feed {
    fn caps(&self) -> Caps {
        CAPS
    }

    fn channels(&self) -> &[Chan] {
        &CHANNELS
    }

    fn command(&mut self, now: Time, cmd: Command, out: &mut Out) {
        let reason = Reject::Denied(Deny::Unsupported);
        let ts = Ts::local(now);
        let e = match cmd {
            Command::Submit(o) => OrderEvent::Rejected {
                coid: o.coid,
                reason,
                ts,
            },
            Command::Amend { coid, .. } => OrderEvent::AmendRejected { coid, reason, ts },
            Command::Cancel { coid } => OrderEvent::CancelRejected { coid, reason, ts },
            Command::Subscribe(key) => return self.want(now, key, out),
            Command::Unsubscribe(key) => return self.stop(&key, out),
            Command::CancelAll { .. } | Command::Snapshot => return,
        };
        out.emit(Event::Order(e));
    }

    fn frame(&mut self, now: Time, chan: Chan, f: Frame<'_>, out: &mut Out) {
        if chan != FEED || !self.up {
            return;
        }
        self.heard = Some(now);
        let r = match f {
            Frame::Binary(b) => self.message(now, b, out),
            Frame::Text(_) => Err(Fault::Protocol("text frame on the feed")),
        };
        if let Err(fault) = r {
            out.close(FEED, Why::Fault(fault));
        }
    }

    fn link(&mut self, now: Time, chan: Chan, link: &Link, out: &mut Out) {
        if chan != FEED {
            return;
        }
        let ts = Ts::local(now);
        match link {
            Link::Up => {
                self.up = true;
                self.heard = Some(now);
                self.seen.fill(None);
                out.emit(Event::Session(SessionEvent::Up { ts }));
                self.subscribe(None, out);
                out.emit(Event::Session(SessionEvent::Ready { ts }));
            }
            Link::Down { why } => {
                self.up = false;
                self.heard = None;
                out.emit(Event::Session(SessionEvent::Down {
                    why: Why::Link(why.clone()),
                    ts,
                }));
            }
        }
    }

    fn reply(&mut self, now: Time, id: u64, reply: Reply<'_>, out: &mut Out) {
        let Some(at) = self.asked.iter().position(|(asked, _)| *asked == id) else {
            return;
        };
        let (_, key) = self.asked.swap_remove(at);
        if self.found(&key, reply, out).is_none() {
            Feed::gap(key, now, out);
        }
    }

    fn tick(&mut self, now: Time, out: &mut Out) {
        if self.deadline().is_some_and(|due| now >= due) {
            self.heard = None;
            out.close(FEED, Why::Heartbeat);
        }
    }

    fn deadline(&self) -> Option<Time> {
        self.heard
            .zip(self.quiet)
            .map(|(heard, limit)| heard + limit)
    }
}
