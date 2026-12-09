use expect_test::expect;
use protowire::Writer;
use time_ns::Time;
use venue::{
    Adapter, Chan, ClientOrderId, Command, Event, Frame, InstrumentId, Link, MarketEvent, Order,
    OrderKind, Out, Px, Qty, Side, Symbol, Tif, VenueId,
};
use venue_upstox::{FEED, Feed, Listing, MAX_KEYS};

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

fn market(w: &mut Writer, quotes: &[Quote]) {
    w.message(2, |full| {
        full.message(1, |ff| {
            ff.message(1, |ltpc| {
                ltpc.double(1, 1000.5);
                ltpc.int64(2, NOW_MS - 40);
            });
            ff.message(2, |level| {
                for q in quotes {
                    quote(level, *q);
                }
            });
            ff.double(5, 1000.31);
            ff.int64(6, 4_500_000);
        });
    });
    w.varint(4, 1);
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
    for e in &out.events {
        match e {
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

expect_test::main!(
    subscribe,
    full_feed,
    several_feeds,
    no_book,
    faults,
    down,
    orders_denied,
);
