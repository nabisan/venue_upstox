use expect_test::expect;
use protowire::Writer;
use time_ns::{Span, Time};
use venue::{
    Adapter, Chan, ClientOrderId, Command, Event, Frame, InstrumentId, InstrumentKind, Link,
    MarketEvent, Order, OrderKind, Out, Px, Qty, Reply, Right, Side, Stream, SubKey, Symbol, Tif,
    VenueId,
};
use venue_upstox::{FEED, Feed, Listing, Lookup, MAX_KEYS, atm_id};

const HDFCBANK: &str = "NSE_EQ|INE040A01034";
const SBIN: &str = "NSE_EQ|INE062A01020";
const NOW_MS: i64 = 1_800_000_000_250;

fn id(s: &str) -> InstrumentId {
    InstrumentId {
        venue: VenueId(3),
        symbol: Symbol::new(s).expect("symbol"),
    }
}

fn listing(sym: &str, key: &str, tick: &str) -> Listing {
    Listing {
        id: id(sym),
        key: key.to_owned(),
        tick: Px::lit(tick),
    }
}

fn feed() -> Feed {
    Feed::new(&[
        listing("HDFCBANK", HDFCBANK, "0.05"),
        listing("SBIN", SBIN, "0.05"),
    ])
    .expect("feed")
}

fn at(s: i64) -> Time {
    Time::from_unix_ns(1_800_000_000_000_000_000 + s * 1_000_000_000)
}

type Quote = (i64, f64, i64, f64);

fn quote(w: &mut Writer, (bq, bp, aq, ap): Quote) {
    w.message(1, |q| {
        if bq != 0 {
            q.int64(1, bq);
        }
        if bp != 0.0 {
            q.double(2, bp);
        }
        if aq != 0 {
            q.int64(3, aq);
        }
        if ap != 0.0 {
            q.double(4, ap);
        }
    });
}

type Last = (f64, i64, i64);

fn traded(w: &mut Writer, last: Option<Last>, quotes: Option<&[Quote]>) {
    w.message(2, |full| {
        full.message(1, |ff| {
            if let Some((ltp, ltt, ltq)) = last {
                ff.message(1, |ltpc| {
                    ltpc.double(1, ltp);
                    ltpc.int64(2, ltt);
                    if ltq != 0 {
                        ltpc.int64(3, ltq);
                    }
                });
            }
            if let Some(quotes) = quotes {
                ff.message(2, |level| {
                    for q in quotes {
                        quote(level, *q);
                    }
                });
            }
            ff.double(5, 1000.31);
            ff.int64(6, 4_500_000);
        });
    });
    w.varint(4, 1);
}

fn market(w: &mut Writer, quotes: &[Quote]) {
    traded(w, Some((1000.5, NOW_MS - 40, 0)), Some(quotes));
}

type Build<'a> = &'a dyn Fn(&mut Writer);

fn response(kind: u64, feeds: &[(&str, Build<'_>)]) -> Vec<u8> {
    let mut w = Writer::new();
    if kind != 0 {
        w.varint(1, kind);
    }
    for (key, build) in feeds {
        w.message(2, |e| {
            e.string(1, key);
            e.message(2, |f| build(f));
        });
    }
    w.int64(3, NOW_MS);
    w.buf
}

fn show(out: &mut Out) {
    for (chan, f) in out.frames.iter() {
        match f {
            Frame::Text(t) => println!("send {chan} text {t}"),
            Frame::Binary(b) => println!("send {chan} binary {}", String::from_utf8_lossy(b)),
        }
    }
    for r in &out.requests {
        println!("request {} {:?} {}", r.id, r.method, r.target);
    }
    for e in &out.events {
        match e {
            Event::Instrument(i) => {
                let InstrumentKind::Option { strike, right } = i.kind else {
                    println!("{i:?}");
                    continue;
                };
                println!(
                    "instrument {} {right:?} strike {strike} lot {} min {} tick {} of {} in {}",
                    i.id.symbol, i.lot, i.min_qty, i.tick, i.base, i.quote
                );
            }
            Event::Market(MarketEvent::Gap { key, ts }) => {
                println!("gap {} recv {}", key.instrument.symbol, ts.recv);
            }
            Event::Market(MarketEvent::Book {
                instrument,
                seq,
                snapshot,
                levels,
                ts,
            }) => {
                let venue = ts.venue.map_or("-".to_owned(), |t| t.to_string());
                println!(
                    "book {} seq {seq} snapshot {snapshot} venue {venue}",
                    instrument.symbol
                );
                for l in levels {
                    let side = match l.side {
                        Side::Buy => "bid",
                        Side::Sell => "ask",
                    };
                    println!("  {side} {} x {}", l.px, l.qty);
                }
            }
            Event::Market(MarketEvent::Trade {
                instrument,
                id,
                px,
                qty,
                aggressor,
                ts,
            }) => {
                let venue = ts.venue.map_or("-".to_owned(), |t| t.to_string());
                println!(
                    "trade {} id {id} {px} x {qty} aggressor {aggressor:?} venue {venue} recv {}",
                    instrument.symbol, ts.recv
                );
            }
            other => println!("{other:?}"),
        }
    }
    for c in &out.close {
        println!("close {c:?}");
    }
    out.clear();
}

fn up(f: &mut Feed, out: &mut Out) {
    f.link(at(0), FEED, &Link::Up, out);
    out.clear();
}

pub fn subscribe() {
    let mut f = feed();
    let mut out = Out::default();
    let msg = response(
        1,
        &[(HDFCBANK, &|w| market(w, &[(10, 999.95, 20, 1000.05)]))],
    );
    f.frame(at(0), FEED, Frame::Binary(&msg), &mut out);
    println!("before up: {} events", out.events.len());
    f.link(at(1), FEED, &Link::Up, &mut out);
    show(&mut out);
    f.link(at(2), Chan(3), &Link::Up, &mut out);
    println!("other channel: {} events", out.events.len());
    f.link(at(3), FEED, &Link::Up, &mut out);
    show(&mut out);
    println!(
        "{:?}",
        Feed::new(&vec![listing("X", "NSE_EQ|X", "0.05"); MAX_KEYS + 1]).err()
    );
    expect!(
        r#"
        before up: 0 events
        send chan 0 binary {"guid":"sub-1","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034","NSE_EQ|INE062A01020"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000001000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000001000000000) } })
        other channel: 0 events
        send chan 0 binary {"guid":"sub-2","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034","NSE_EQ|INE062A01020"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000003000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000003000000000) } })
        Some("2001 instruments, full mode allows 2000")
        "#
    );
}

pub fn full_feed() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let quotes = [
        (120, 1000.05, 75, 1000.1),
        (300, 1000.0, 0, 0.0),
        (0, 0.0, 40, 1000.2),
        (55, 999.9, 10, 1000.25),
        (5, 999.85, 900, 1000.3),
    ];
    let msg = response(0, &[(HDFCBANK, &|w| market(w, &quotes))]);
    f.frame(at(1), FEED, Frame::Binary(&msg), &mut out);
    show(&mut out);
    let msg = response(1, &[(HDFCBANK, &|w| market(w, &quotes[..1]))]);
    f.frame(at(2), FEED, Frame::Binary(&msg), &mut out);
    show(&mut out);
    let msg = response(1, &[(HDFCBANK, &|w| market(w, &[]))]);
    f.frame(at(3), FEED, Frame::Binary(&msg), &mut out);
    show(&mut out);
    expect!(
        r"
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.050000000 x 120.000000000
          bid 1000.000000000 x 300.000000000
          bid 999.900000000 x 55.000000000
          bid 999.850000000 x 5.000000000
          ask 1000.100000000 x 75.000000000
          ask 1000.200000000 x 40.000000000
          ask 1000.250000000 x 10.000000000
          ask 1000.300000000 x 900.000000000
        book HDFCBANK seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.050000000 x 120.000000000
          ask 1000.100000000 x 75.000000000
        book HDFCBANK seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
        "
    );
}

pub fn several_feeds() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let msg = response(
        1,
        &[
            (SBIN, &|w| market(w, &[(10, 812.5, 20, 812.55)])),
            (HDFCBANK, &|w| market(w, &[(1, 1000.0, 2, 1000.05)])),
            (SBIN, &|w| market(w, &[(11, 812.5, 20, 812.55)])),
        ],
    );
    f.frame(at(1), FEED, Frame::Binary(&msg), &mut out);
    show(&mut out);
    expect!(
        r"
        book SBIN seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 812.500000000 x 10.000000000
          ask 812.550000000 x 20.000000000
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        book SBIN seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 812.500000000 x 11.000000000
          ask 812.550000000 x 20.000000000
        "
    );
}

pub fn no_book() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let mut info = Writer::new();
    info.varint(1, 2);
    info.message(4, |m| {
        m.message(1, |e| {
            e.string(1, "NSE_EQ");
            e.varint(2, 2);
        });
    });
    info.int64(3, NOW_MS);
    f.frame(at(1), FEED, Frame::Binary(&info.buf), &mut out);
    println!("market_info: {} events", out.events.len());
    let ltpc = response(
        1,
        &[(HDFCBANK, &|w| {
            w.message(1, |l| l.double(1, 1000.5));
        })],
    );
    f.frame(at(1), FEED, Frame::Binary(&ltpc), &mut out);
    println!("ltpc only: {} events", out.events.len());
    let index = response(
        1,
        &[(HDFCBANK, &|w| {
            w.message(2, |full| {
                full.message(2, |i| i.message(1, |l| l.double(1, 24_000.5)));
            });
        })],
    );
    f.frame(at(1), FEED, Frame::Binary(&index), &mut out);
    println!("index feed: {} events", out.events.len());
    let no_depth = response(
        1,
        &[(HDFCBANK, &|w| {
            w.message(2, |full| full.message(1, |ff| ff.double(5, 1000.0)));
        })],
    );
    f.frame(at(1), FEED, Frame::Binary(&no_depth), &mut out);
    println!("market feed without depth: {} events", out.events.len());
    let mut extra = response(
        1,
        &[(HDFCBANK, &|w| {
            w.string(99, "future field");
            market(w, &[(1, 1000.0, 2, 1000.05)]);
        })],
    );
    let mut tail = Writer::new();
    tail.varint(77, 5);
    extra.extend_from_slice(&tail.buf);
    f.frame(at(1), FEED, Frame::Binary(&extra), &mut out);
    show(&mut out);
    expect!(
        r"
        market_info: 0 events
        ltpc only: 0 events
        index feed: 0 events
        market feed without depth: 0 events
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        "
    );
}

pub fn faults() {
    let unknown = response(1, &[("NSE_EQ|INE000000000", &|w| market(w, &[]))]);
    let mut truncated = response(1, &[(HDFCBANK, &|w| market(w, &[(1, 1000.0, 2, 1000.05)]))]);
    truncated.truncate(truncated.len() - 12);
    let mut ts_string = Writer::new();
    ts_string.string(3, "now");
    let mut ts_negative = Writer::new();
    ts_negative.int64(3, -1);
    let negative = response(1, &[(HDFCBANK, &|w| market(w, &[(-5, 1000.0, 0, 0.0)]))]);
    let zero_price = response(1, &[(HDFCBANK, &|w| market(w, &[(0, 0.0, 5, 0.0)]))]);
    let nan = response(1, &[(HDFCBANK, &|w| market(w, &[(5, f64::NAN, 0, 0.0)]))]);
    let sub_tick = response(1, &[(HDFCBANK, &|w| market(w, &[(5, 0.02, 0, 0.0)]))]);
    let group = vec![0x0b_u8];
    let binaries: [(&str, &[u8]); 9] = [
        ("unknown key", &unknown),
        ("truncated", &truncated),
        ("currentTs as string", &ts_string.buf),
        ("currentTs negative", &ts_negative.buf),
        ("negative quantity", &negative),
        ("zero price", &zero_price),
        ("nan price", &nan),
        ("price under half a tick", &sub_tick),
        ("group", &group),
    ];
    for (name, b) in binaries {
        let mut f = feed();
        let mut out = Out::default();
        up(&mut f, &mut out);
        f.frame(at(1), FEED, Frame::Binary(b), &mut out);
        print!("{name}: ");
        show(&mut out);
    }
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    f.frame(at(1), FEED, Frame::Text("{}"), &mut out);
    print!("text: ");
    show(&mut out);
    expect!(
        r#"
        unknown key: close Chan(Chan(0), Fault(Protocol("feed for an instrument not subscribed")))
        truncated: close Chan(Chan(0), Fault(Protocol("protobuf: truncated")))
        currentTs as string: close Chan(Chan(0), Fault(Protocol("protobuf: field has an unexpected wire type")))
        currentTs negative: close Chan(Chan(0), Fault(Protocol("currentTs out of range")))
        negative quantity: close Chan(Chan(0), Fault(Protocol("depth: negative quantity")))
        zero price: close Chan(Chan(0), Fault(Protocol("depth: price not positive")))
        nan price: close Chan(Chan(0), Fault(Precision))
        price under half a tick: close Chan(Chan(0), Fault(Protocol("depth: price not positive")))
        group: close Chan(Chan(0), Fault(Protocol("protobuf: invalid wire type")))
        text: close Chan(Chan(0), Fault(Protocol("text frame on the feed")))
        "#
    );
}

pub fn down() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    f.link(
        at(1),
        FEED,
        &Link::Down {
            why: "closed by peer: 1008 \"invalid token\"".to_owned(),
        },
        &mut out,
    );
    show(&mut out);
    let msg = response(1, &[(HDFCBANK, &|w| market(w, &[(1, 1000.0, 2, 1000.05)]))]);
    f.frame(at(2), FEED, Frame::Binary(&msg), &mut out);
    println!("after down: {} events", out.events.len());
    f.link(at(3), FEED, &Link::Up, &mut out);
    out.clear();
    f.frame(at(4), FEED, Frame::Binary(&msg), &mut out);
    show(&mut out);
    expect!(
        r#"
        Session(Down { why: Link("closed by peer: 1008 \"invalid token\""), ts: Ts { venue: None, recv: Time(1800000001000000000) } })
        after down: 0 events
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        "#
    );
}

pub fn orders_denied() {
    let mut f = feed();
    let mut out = Out::default();
    f.command(
        at(1),
        Command::Submit(Order {
            coid: ClientOrderId(1),
            instrument: id("HDFCBANK"),
            side: Side::Buy,
            qty: Qty::lit("1"),
            kind: OrderKind::Limit(Px::lit("1000")),
            tif: Tif::Gtc,
            post_only: false,
            reduce_only: false,
        }),
        &mut out,
    );
    f.command(
        at(1),
        Command::Cancel {
            coid: ClientOrderId(1),
        },
        &mut out,
    );
    f.command(at(1), Command::Snapshot, &mut out);
    show(&mut out);
    expect!(
        r"
        Order(Rejected { coid: ClientOrderId(1), reason: Denied(Unsupported), ts: Ts { venue: None, recv: Time(1800000001000000000) } })
        Order(CancelRejected { coid: ClientOrderId(1), reason: Denied(Unsupported), ts: Ts { venue: None, recv: Time(1800000001000000000) } })
        "
    );
}

const T0: i64 = NOW_MS - 400;
const ONE: [Quote; 1] = [(1, 1000.0, 2, 1000.05)];

fn tick(f: &mut Feed, out: &mut Out, name: &str, feeds: &[(&str, Build<'_>)]) {
    f.frame(at(1), FEED, Frame::Binary(&response(1, feeds)), out);
    println!("{name}:");
    show(out);
}

pub fn trades() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let cases: [(&str, Option<Last>, bool); 11] = [
        ("first message", Some((1000.0, T0, 5)), true),
        ("ltt forward", Some((1000.05, T0 + 100, 12)), true),
        ("same ltt", Some((1000.05, T0 + 100, 12)), true),
        (
            "same ltt, other price and quantity",
            Some((1000.1, T0 + 100, 9)),
            true,
        ),
        ("ltt back", Some((1000.0, T0 + 50, 4)), true),
        (
            "ltt forward, no quantity",
            Some((1000.0, T0 + 200, 0)),
            true,
        ),
        (
            "that ltt again, with a quantity",
            Some((1000.0, T0 + 200, 7)),
            true,
        ),
        ("no ltpc", None, true),
        (
            "ltt forward after no ltpc",
            Some((999.95, T0 + 300, 3)),
            true,
        ),
        ("price off the tick", Some((1000.07, T0 + 310, 1)), true),
        ("ltpc without depth", Some((1000.1, T0 + 320, 2)), false),
    ];
    for (name, last, book) in cases {
        let quotes = book.then_some(&ONE[..]);
        tick(
            &mut f,
            &mut out,
            name,
            &[(HDFCBANK, &|w| traded(w, last, quotes))],
        );
    }
    expect!(
        r"
        first message:
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt forward:
        trade HDFCBANK id 1799999999950 1000.050000000 x 12.000000000 aggressor None venue 2027-01-15T07:59:59.950000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        same ltt:
        book HDFCBANK seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        same ltt, other price and quantity:
        book HDFCBANK seq 4 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt back:
        book HDFCBANK seq 5 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt forward, no quantity:
        book HDFCBANK seq 6 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        that ltt again, with a quantity:
        book HDFCBANK seq 7 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        no ltpc:
        book HDFCBANK seq 8 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt forward after no ltpc:
        trade HDFCBANK id 1800000000150 999.950000000 x 3.000000000 aggressor None venue 2027-01-15T08:00:00.150000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 9 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        price off the tick:
        trade HDFCBANK id 1800000000160 1000.050000000 x 1.000000000 aggressor None venue 2027-01-15T08:00:00.160000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 10 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltpc without depth:
        trade HDFCBANK id 1800000000170 1000.100000000 x 2.000000000 aggressor None venue 2027-01-15T08:00:00.170000000Z recv 2027-01-15T08:00:01.000000000Z
        "
    );
}

pub fn trades_by_listing() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let sbin: [Quote; 1] = [(10, 812.5, 20, 812.55)];
    tick(
        &mut f,
        &mut out,
        "first of HDFCBANK",
        &[(HDFCBANK, &|w| traded(w, Some((1000.0, T0, 5)), Some(&ONE)))],
    );
    tick(
        &mut f,
        &mut out,
        "first of SBIN, HDFCBANK forward",
        &[
            (SBIN, &|w| {
                traded(w, Some((812.5, T0 + 100, 30)), Some(&sbin));
            }),
            (HDFCBANK, &|w| {
                traded(w, Some((1000.05, T0 + 100, 6)), Some(&ONE));
            }),
        ],
    );
    tick(
        &mut f,
        &mut out,
        "both forward, SBIN twice",
        &[
            (SBIN, &|w| {
                traded(w, Some((812.55, T0 + 200, 40)), Some(&sbin));
            }),
            (HDFCBANK, &|w| {
                traded(w, Some((1000.0, T0 + 150, 7)), Some(&ONE));
            }),
            (SBIN, &|w| {
                traded(w, Some((812.5, T0 + 250, 50)), Some(&sbin));
            }),
        ],
    );
    expect!(
        r"
        first of HDFCBANK:
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        first of SBIN, HDFCBANK forward:
        book SBIN seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 812.500000000 x 10.000000000
          ask 812.550000000 x 20.000000000
        trade HDFCBANK id 1799999999950 1000.050000000 x 6.000000000 aggressor None venue 2027-01-15T07:59:59.950000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        both forward, SBIN twice:
        trade SBIN id 1800000000050 812.550000000 x 40.000000000 aggressor None venue 2027-01-15T08:00:00.050000000Z recv 2027-01-15T08:00:01.000000000Z
        book SBIN seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 812.500000000 x 10.000000000
          ask 812.550000000 x 20.000000000
        trade HDFCBANK id 1800000000000 1000.000000000 x 7.000000000 aggressor None venue 2027-01-15T08:00:00.000000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        trade SBIN id 1800000000100 812.500000000 x 50.000000000 aggressor None venue 2027-01-15T08:00:00.100000000Z recv 2027-01-15T08:00:01.000000000Z
        book SBIN seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 812.500000000 x 10.000000000
          ask 812.550000000 x 20.000000000
        "
    );
}

pub fn trades_after_up() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let one = |name: &str, f: &mut Feed, out: &mut Out, last: Last| {
        tick(
            f,
            out,
            name,
            &[(HDFCBANK, &|w| traded(w, Some(last), Some(&ONE)))],
        );
    };
    one("first message", &mut f, &mut out, (1000.0, T0, 5));
    one("ltt forward", &mut f, &mut out, (1000.05, T0 + 100, 12));
    f.link(
        at(2),
        FEED,
        &Link::Down {
            why: "closed".to_owned(),
        },
        &mut out,
    );
    f.link(at(3), FEED, &Link::Up, &mut out);
    out.clear();
    one(
        "first after up, ltt forward",
        &mut f,
        &mut out,
        (1000.1, T0 + 200, 8),
    );
    one("ltt forward", &mut f, &mut out, (1000.0, T0 + 300, 9));
    expect!(
        r"
        first message:
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt forward:
        trade HDFCBANK id 1799999999950 1000.050000000 x 12.000000000 aggressor None venue 2027-01-15T07:59:59.950000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        first after up, ltt forward:
        book HDFCBANK seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        ltt forward:
        trade HDFCBANK id 1800000000150 1000.000000000 x 9.000000000 aggressor None venue 2027-01-15T08:00:00.150000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 4 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        "
    );
}

pub fn trade_faults() {
    let cases: [(&str, Last, Last); 10] = [
        ("negative quantity", (1000.0, T0, 5), (1000.0, T0 + 1, -5)),
        (
            "negative quantity first",
            (1000.0, T0, -5),
            (1000.0, T0 + 1, 5),
        ),
        (
            "negative quantity, same ltt",
            (1000.0, T0, 5),
            (1000.0, T0, -5),
        ),
        ("zero price", (1000.0, T0, 5), (0.0, T0 + 1, 5)),
        ("negative price", (1000.0, T0, 5), (-1000.0, T0 + 1, 5)),
        (
            "price under half a tick",
            (1000.0, T0, 5),
            (0.02, T0 + 1, 5),
        ),
        ("nan price", (1000.0, T0, 5), (f64::NAN, T0 + 1, 5)),
        ("negative ltt", (1000.0, T0, 5), (1000.0, -1, 5)),
        ("ltt past the range", (1000.0, T0, 5), (1000.0, i64::MAX, 5)),
        (
            "quantity past the range",
            (1000.0, T0, 5),
            (1000.0, T0 + 1, i64::MAX),
        ),
    ];
    for (name, first, second) in cases {
        let mut f = feed();
        let mut out = Out::default();
        up(&mut f, &mut out);
        for last in [first, second] {
            let msg = response(1, &[(HDFCBANK, &|w| traded(w, Some(last), None))]);
            f.frame(at(1), FEED, Frame::Binary(&msg), &mut out);
        }
        print!("{name}: ");
        show(&mut out);
    }
    let quiet: [(&str, Last, Last); 3] = [
        ("zero price first", (0.0, T0, 5), (1000.0, T0 + 1, 5)),
        ("nan price, same ltt", (1000.0, T0, 5), (f64::NAN, T0, 5)),
        ("zero price, no quantity", (1000.0, T0, 5), (0.0, T0 + 1, 0)),
    ];
    for (name, first, second) in quiet {
        let mut f = feed();
        let mut out = Out::default();
        up(&mut f, &mut out);
        for last in [first, second] {
            let msg = response(1, &[(HDFCBANK, &|w| traded(w, Some(last), None))]);
            f.frame(at(1), FEED, Frame::Binary(&msg), &mut out);
        }
        println!("{name}:");
        show(&mut out);
    }
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let wrong = response(
        1,
        &[(HDFCBANK, &|w| {
            w.message(2, |full| full.message(1, |ff| ff.int64(1, 7)));
        })],
    );
    f.frame(at(1), FEED, Frame::Binary(&wrong), &mut out);
    print!("ltpc as a number: ");
    show(&mut out);
    expect!(
        r#"
        negative quantity: close Chan(Chan(0), Fault(Protocol("ltpc: negative quantity")))
        negative quantity first: close Chan(Chan(0), Fault(Protocol("ltpc: negative quantity")))
        negative quantity, same ltt: close Chan(Chan(0), Fault(Protocol("ltpc: negative quantity")))
        zero price: close Chan(Chan(0), Fault(Protocol("ltpc: price not positive")))
        negative price: close Chan(Chan(0), Fault(Protocol("ltpc: price not positive")))
        price under half a tick: close Chan(Chan(0), Fault(Protocol("ltpc: price not positive")))
        nan price: close Chan(Chan(0), Fault(Precision))
        negative ltt: close Chan(Chan(0), Fault(Protocol("ltt out of range")))
        ltt past the range: close Chan(Chan(0), Fault(Protocol("ltt out of range")))
        quantity past the range: close Chan(Chan(0), Fault(Precision))
        zero price first:
        trade HDFCBANK id 1799999999851 1000.000000000 x 5.000000000 aggressor None venue 2027-01-15T07:59:59.851000000Z recv 2027-01-15T08:00:01.000000000Z
        nan price, same ltt:
        zero price, no quantity:
        ltpc as a number: close Chan(Chan(0), Fault(Protocol("protobuf: field has an unexpected wire type")))
        "#
    );
}

const OPTIONS: &str = r#"{"status":"success","data":[
  {"segment":"NSE_FO","instrument_key":"NSE_FO|71001","trading_symbol":"RELIANCE 1300 CE 29 DEC 26",
   "tick_size":5.0,"lot_size":500,"instrument_type":"CE","underlying_symbol":"RELIANCE",
   "strike_price":1300.0,"expiry":"2026-12-29"},
  {"segment":"NSE_FO","instrument_key":"NSE_FO|71002","trading_symbol":"RELIANCE 1300 PE 29 DEC 26",
   "tick_size":5.0,"lot_size":500,"instrument_type":"PE","underlying_symbol":"RELIANCE",
   "strike_price":1300.0,"expiry":"2026-12-29"},
  {"segment":"NSE_FO","instrument_key":"NSE_FO|72001","trading_symbol":"RELINFRA 262.5 CE 29 DEC 26",
   "tick_size":5,"lot_size":1300,"instrument_type":"CE","underlying_symbol":"RELINFRA",
   "strike_price":262.5,"expiry":"2026-12-29"}]}"#;
const CALL: &str = "NSE_FO|71001";

fn asking() -> Feed {
    Feed::with(&[listing("HDFCBANK", HDFCBANK, "0.05")], lookup()).expect("feed")
}

fn key(instrument: InstrumentId) -> SubKey {
    SubKey {
        instrument,
        stream: Stream::Trades,
    }
}

fn name(underlying: &str, right: Right) -> SubKey {
    key(atm_id(VenueId(3), underlying, right).expect("name"))
}

fn ask(f: &mut Feed, out: &mut Out, what: &str, key: SubKey) {
    f.command(at(2), Command::Subscribe(key), out);
    println!("{what}:");
    show(out);
}

fn answer(f: &mut Feed, out: &mut Out, what: &str, id: u64, reply: Reply<'_>) {
    f.reply(at(3), id, reply, out);
    println!("{what}:");
    show(out);
}

fn ok(body: &str) -> Reply<'_> {
    Reply::Response {
        status: 200,
        body: body.as_bytes(),
    }
}

pub fn ask_option() {
    let mut f = asking();
    let mut out = Out::default();
    up(&mut f, &mut out);
    ask(
        &mut f,
        &mut out,
        "ask the call",
        name("RELIANCE", Right::Call),
    );
    ask(
        &mut f,
        &mut out,
        "ask it again",
        name("RELIANCE", Right::Call),
    );
    tick(
        &mut f,
        &mut out,
        "a stock meanwhile",
        &[(HDFCBANK, &|w| market(w, &ONE))],
    );
    answer(&mut f, &mut out, "answer", 1, ok(OPTIONS));
    println!("listings {}", f.listings().len());
    let first = |w: &mut Writer| traded(w, Some((41.5, T0, 500)), Some(&[(500, 41.4, 500, 41.6)]));
    tick(&mut f, &mut out, "its first message", &[(CALL, &first)]);
    let moved = [(500, 41.5, 500, 41.7)];
    let next = |w: &mut Writer| traded(w, Some((41.6, T0 + 100, 1000)), Some(&moved));
    tick(&mut f, &mut out, "its next", &[(CALL, &next)]);
    ask(
        &mut f,
        &mut out,
        "ask the put",
        name("RELIANCE", Right::Put),
    );
    answer(&mut f, &mut out, "answer", 2, ok(OPTIONS));
    ask(
        &mut f,
        &mut out,
        "ask the call by name again",
        name("RELIANCE", Right::Call),
    );
    answer(&mut f, &mut out, "answer", 3, ok(OPTIONS));
    println!("listings {}", f.listings().len());
    answer(
        &mut f,
        &mut out,
        "an answer nobody asked for",
        9,
        ok(OPTIONS),
    );
    expect!(
        r#"
        ask the call:
        request 1 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        ask it again:
        a stock meanwhile:
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        answer:
        send chan 0 binary {"guid":"sub-2","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_FO|71001"]}}
        instrument RELIANCE 1300 CE 29 DEC 26 Call strike 1300.000000000 lot 500.000000000 min 500.000000000 tick 0.050000000 of RELIANCE in INR
        listings 2
        its first message:
        book RELIANCE 1300 CE 29 DEC 26 seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 41.400000000 x 500.000000000
          ask 41.600000000 x 500.000000000
        its next:
        trade RELIANCE 1300 CE 29 DEC 26 id 1799999999950 41.600000000 x 1000.000000000 aggressor None venue 2027-01-15T07:59:59.950000000Z recv 2027-01-15T08:00:01.000000000Z
        book RELIANCE 1300 CE 29 DEC 26 seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 41.500000000 x 500.000000000
          ask 41.700000000 x 500.000000000
        ask the put:
        request 2 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        send chan 0 binary {"guid":"sub-3","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_FO|71002"]}}
        instrument RELIANCE 1300 PE 29 DEC 26 Put strike 1300.000000000 lot 500.000000000 min 500.000000000 tick 0.050000000 of RELIANCE in INR
        ask the call by name again:
        request 3 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        instrument RELIANCE 1300 CE 29 DEC 26 Call strike 1300.000000000 lot 500.000000000 min 500.000000000 tick 0.050000000 of RELIANCE in INR
        listings 3
        an answer nobody asked for:
        "#
    );
}

fn lookup() -> Lookup {
    Lookup {
        exchange: "NSE".to_owned(),
        segment: "NSE_FO".to_owned(),
        expiry: "current_month".to_owned(),
    }
}

pub fn ask_fails() {
    let mut out = Out::default();
    let mut plain = feed();
    up(&mut plain, &mut out);
    let call = name("RELIANCE", Right::Call);
    ask(&mut plain, &mut out, "no lookup set", call);
    let mut f = asking();
    up(&mut f, &mut out);
    ask(
        &mut f,
        &mut out,
        "not listed, not a name",
        key(id("RELIANCE")),
    );
    ask(&mut f, &mut out, "not a right", key(id("RELIANCE ATM FUT")));
    let (lost, late) = (Reply::Lost { sent: true }, Reply::Timeout);
    let (status, body) = (500, &b"{}"[..]);
    let replies = [
        ("status 500", Reply::Response { status, body }),
        ("lost", lost),
        ("timeout", late),
    ];
    for (i, (what, reply)) in (1..).zip(replies) {
        f.command(at(2), Command::Subscribe(call), &mut out);
        out.clear();
        answer(&mut f, &mut out, what, i, reply);
    }
    println!("listings {}", f.listings().len());
    let full = vec![listing("X", "NSE_EQ|X", "0.05"); MAX_KEYS];
    let mut full = Feed::with(&full, lookup()).expect("feed");
    ask(&mut full, &mut out, "no room", call);
    answer(&mut full, &mut out, "answer", 1, ok(OPTIONS));
    let expiry = "next month".to_owned();
    let bad = Lookup { expiry, ..lookup() };
    println!("{:?}", Feed::with(&[], bad).err());
    expect!(
        r#"
        no lookup set:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:02.000000000Z
        not listed, not a name:
        gap RELIANCE recv 2027-01-15T08:00:02.000000000Z
        not a right:
        gap RELIANCE ATM FUT recv 2027-01-15T08:00:02.000000000Z
        status 500:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        lost:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        timeout:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        listings 1
        no room:
        request 1 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        Some("options: next month: not an expiry")
        "#
    );
}

pub fn ask_answered_wrong() {
    let mut out = Out::default();
    let mut f = asking();
    up(&mut f, &mut out);
    let symbol = "RELIANCE 1300 CE 29 DEC 26";
    let bodies = [
        ("not json", "RELIANCE", "<html>".to_owned()),
        ("no put listed", "RELINFRA", OPTIONS.to_owned()),
        ("another stock answered", "SBIN", OPTIONS.to_owned()),
        (
            "symbol too long",
            "RELIANCE",
            OPTIONS.replace(symbol, "RELIANCE INDUSTRIES 1300 CE 29 DEC 26"),
        ),
        (
            "symbol listed under another key",
            "RELIANCE",
            OPTIONS.replace(symbol, "HDFCBANK"),
        ),
        (
            "key listed as another instrument",
            "RELIANCE",
            OPTIONS.replace(CALL, HDFCBANK),
        ),
    ];
    for (i, (what, underlying, body)) in (1..).zip(&bodies) {
        ask(&mut f, &mut out, what, name(underlying, Right::Call));
        answer(&mut f, &mut out, "answer", i, ok(body));
    }
    ask(&mut f, &mut out, "not utf-8", name("RELIANCE", Right::Call));
    let (status, body) = (200, &[0xff][..]);
    answer(
        &mut f,
        &mut out,
        "answer",
        7,
        Reply::Response { status, body },
    );
    println!("listings {}", f.listings().len());
    expect!(
        r"
        not json:
        request 1 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        no put listed:
        request 2 Get /v2/instruments/search?query=RELINFRA&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELINFRA ATM CE recv 2027-01-15T08:00:03.000000000Z
        another stock answered:
        request 3 Get /v2/instruments/search?query=SBIN&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap SBIN ATM CE recv 2027-01-15T08:00:03.000000000Z
        symbol too long:
        request 4 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        symbol listed under another key:
        request 5 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        key listed as another instrument:
        request 6 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        not utf-8:
        request 7 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        gap RELIANCE ATM CE recv 2027-01-15T08:00:03.000000000Z
        listings 1
        "
    );
}

fn stop(f: &mut Feed, out: &mut Out, what: &str, sym: &str) {
    f.command(at(2), Command::Unsubscribe(key(id(sym))), out);
    println!("{what}:");
    show(out);
}

fn link(f: &mut Feed, out: &mut Out, what: &str, s: i64) {
    f.link(at(s), FEED, &Link::Up, out);
    println!("{what}:");
    show(out);
}

pub fn unsubscribe() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    let last = |ltt: i64| move |w: &mut Writer| traded(w, Some((1000.0, ltt, 5)), Some(&ONE));
    let both = |ltt: i64| [(HDFCBANK, last(ltt)), (SBIN, last(ltt))];
    let (first, second) = (both(T0), both(T0 + 100));
    tick(
        &mut f,
        &mut out,
        "baseline",
        &[(first[0].0, &first[0].1), (first[1].0, &first[1].1)],
    );
    stop(&mut f, &mut out, "unsubscribe", "HDFCBANK");
    stop(&mut f, &mut out, "again", "HDFCBANK");
    stop(&mut f, &mut out, "not listed", "RELIANCE");
    tick(
        &mut f,
        &mut out,
        "a late message for it, and another stock",
        &[(second[0].0, &second[0].1), (second[1].0, &second[1].1)],
    );
    ask(
        &mut f,
        &mut out,
        "subscribe one already on",
        key(id("SBIN")),
    );
    ask(&mut f, &mut out, "subscribe again", key(id("HDFCBANK")));
    let (third, fourth) = (last(T0 + 200), last(T0 + 300));
    tick(
        &mut f,
        &mut out,
        "its first message is a baseline again",
        &[(HDFCBANK, &third)],
    );
    tick(&mut f, &mut out, "then a trade", &[(HDFCBANK, &fourth)]);
    expect!(
        r#"
        baseline:
        book HDFCBANK seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        book SBIN seq 1 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        unsubscribe:
        send chan 0 binary {"guid":"unsub-2","method":"unsub","data":{"instrumentKeys":["NSE_EQ|INE040A01034"]}}
        again:
        not listed:
        a late message for it, and another stock:
        trade SBIN id 1799999999950 1000.000000000 x 5.000000000 aggressor None venue 2027-01-15T07:59:59.950000000Z recv 2027-01-15T08:00:01.000000000Z
        book SBIN seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        subscribe one already on:
        subscribe again:
        send chan 0 binary {"guid":"sub-3","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034"]}}
        its first message is a baseline again:
        book HDFCBANK seq 2 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        then a trade:
        trade HDFCBANK id 1800000000150 1000.000000000 x 5.000000000 aggressor None venue 2027-01-15T08:00:00.150000000Z recv 2027-01-15T08:00:01.000000000Z
        book HDFCBANK seq 3 snapshot true venue 2027-01-15T08:00:00.250000000Z
          bid 1000.000000000 x 1.000000000
          ask 1000.050000000 x 2.000000000
        "#
    );
}

pub fn relink() {
    let mut f = feed();
    let mut out = Out::default();
    up(&mut f, &mut out);
    stop(&mut f, &mut out, "unsubscribe", "SBIN");
    link(&mut f, &mut out, "link up again", 4);
    let why = "closed".to_owned();
    f.link(at(5), FEED, &Link::Down { why }, &mut out);
    out.clear();
    stop(&mut f, &mut out, "unsubscribe while down", "HDFCBANK");
    ask(&mut f, &mut out, "subscribe while down", key(id("SBIN")));
    link(&mut f, &mut out, "link up", 6);
    stop(&mut f, &mut out, "unsubscribe the last", "SBIN");
    link(&mut f, &mut out, "link up with nothing on", 7);
    let mut f = asking();
    let call = name("RELIANCE", Right::Call);
    ask(&mut f, &mut out, "ask before the link is up", call);
    answer(&mut f, &mut out, "answer", 1, ok(OPTIONS));
    link(&mut f, &mut out, "link up", 8);
    expect!(
        r#"
        unsubscribe:
        send chan 0 binary {"guid":"unsub-2","method":"unsub","data":{"instrumentKeys":["NSE_EQ|INE062A01020"]}}
        link up again:
        send chan 0 binary {"guid":"sub-3","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000004000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000004000000000) } })
        unsubscribe while down:
        subscribe while down:
        link up:
        send chan 0 binary {"guid":"sub-4","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE062A01020"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000006000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000006000000000) } })
        unsubscribe the last:
        send chan 0 binary {"guid":"unsub-5","method":"unsub","data":{"instrumentKeys":["NSE_EQ|INE062A01020"]}}
        link up with nothing on:
        Session(Up { ts: Ts { venue: None, recv: Time(1800000007000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000007000000000) } })
        ask before the link is up:
        request 1 Get /v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30
        answer:
        instrument RELIANCE 1300 CE 29 DEC 26 Call strike 1300.000000000 lot 500.000000000 min 500.000000000 tick 0.050000000 of RELIANCE in INR
        link up:
        send chan 0 binary {"guid":"sub-1","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034","NSE_FO|71001"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000008000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000008000000000) } })
        "#
    );
}

fn due(f: &mut Feed, out: &mut Out, what: &str, s: i64) {
    f.tick(at(s), out);
    println!("{what}: deadline {:?}", f.deadline());
    show(out);
}

pub fn quiet() {
    let mut out = Out::default();
    let mut f = feed();
    up(&mut f, &mut out);
    println!("no limit: deadline {:?}", f.deadline());
    let mut f = feed().quiet(Span::seconds(30));
    println!("before the link: deadline {:?}", f.deadline());
    up(&mut f, &mut out);
    due(&mut f, &mut out, "29 s after the link", 29);
    let msg = response(1, &[(HDFCBANK, &|w| market(w, &ONE))]);
    f.frame(at(29), FEED, Frame::Binary(&msg), &mut out);
    out.clear();
    due(&mut f, &mut out, "1 s after a frame", 30);
    due(&mut f, &mut out, "30 s after the frame", 59);
    due(&mut f, &mut out, "again before the link is down", 60);
    let why = "heartbeat".to_owned();
    f.link(at(60), FEED, &Link::Down { why }, &mut out);
    out.clear();
    due(&mut f, &mut out, "down", 120);
    link(&mut f, &mut out, "link up", 125);
    due(&mut f, &mut out, "30 s after the new link", 155);
    expect!(
        r#"
        no limit: deadline None
        before the link: deadline None
        29 s after the link: deadline Some(Time(1800000030000000000))
        1 s after a frame: deadline Some(Time(1800000059000000000))
        30 s after the frame: deadline None
        close Chan(Chan(0), Heartbeat)
        again before the link is down: deadline None
        down: deadline None
        link up:
        send chan 0 binary {"guid":"sub-2","method":"sub","data":{"mode":"full","instrumentKeys":["NSE_EQ|INE040A01034","NSE_EQ|INE062A01020"]}}
        Session(Up { ts: Ts { venue: None, recv: Time(1800000125000000000) } })
        Session(Ready { ts: Ts { venue: None, recv: Time(1800000125000000000) } })
        30 s after the new link: deadline None
        close Chan(Chan(0), Heartbeat)
        "#
    );
}

expect_test::main!(
    subscribe,
    full_feed,
    several_feeds,
    no_book,
    faults,
    down,
    orders_denied,
    trades,
    trades_by_listing,
    trades_after_up,
    trade_faults,
    ask_option,
    ask_fails,
    ask_answered_wrong,
    unsubscribe,
    relink,
    quiet,
);
