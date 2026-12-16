use std::fmt::Write;

use fixed::Rounding;
use jsonaf::JsonOf;
use protowire::{Error, Reader};
use time_ns::Time;
use venue::{
    Adapter, Address, Amend, Caps, Chan, Command, Deny, Event, Fault, Flags, Frame, InstrumentId,
    Kinds, Level, Link, MarketEvent, OrderEvent, Out, Px, Qty, Reject, Reply, Sep, SessionEvent,
    Side, TradeId, Ts, Why,
};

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
        })
    }

    pub fn listings(&self) -> &[Listing] {
        &self.listings
    }

    fn subscribe(&mut self, out: &mut Out) {
        self.subs += 1;
        self.guid.clear();
        let _ = write!(self.guid, "sub-{}", self.subs);
        self.sub.clear();
        let msg = Sub {
            guid: &self.guid,
            method: "sub",
            data: SubData {
                mode: "full",
                keys: self.listings.iter().map(|l| l.key.as_str()).collect(),
            },
        };
        match jsonaf::write(&msg, &mut self.sub) {
            Ok(()) => out.frames.push(FEED, Frame::Binary(self.sub.as_bytes())),
            Err(_) => out.close(
                FEED,
                Why::Fault(Fault::Protocol("subscribe: not encodable")),
            ),
        }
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
            Command::CancelAll { .. }
            | Command::Subscribe(_)
            | Command::Unsubscribe(_)
            | Command::Snapshot => return,
        };
        out.emit(Event::Order(e));
    }

    fn frame(&mut self, now: Time, chan: Chan, f: Frame<'_>, out: &mut Out) {
        if chan != FEED || !self.up {
            return;
        }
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
                self.seen.fill(None);
                out.emit(Event::Session(SessionEvent::Up { ts }));
                self.subscribe(out);
                out.emit(Event::Session(SessionEvent::Ready { ts }));
            }
            Link::Down { why } => {
                self.up = false;
                out.emit(Event::Session(SessionEvent::Down {
                    why: Why::Link(why.clone()),
                    ts,
                }));
            }
        }
    }

    fn reply(&mut self, _: Time, _: u64, _: Reply<'_>, _: &mut Out) {}

    fn tick(&mut self, _: Time, _: &mut Out) {}

    fn deadline(&self) -> Option<Time> {
        None
    }
}
