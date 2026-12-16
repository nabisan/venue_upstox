use expect_test::expect;
use venue::{InstrumentId, Right, Symbol, VenueId};
use venue_upstox::Credentials;
use venue_upstox::rest::{
    atm, atm_id, atm_name, failure, listing, options_target, parse_authorize, parse_candles,
    parse_options, parse_search,
};

pub fn credentials() {
    for text in [
        "access_token abc.def\n",
        "# upstox\n\naccess_token   abc.def  \n",
        "",
        "access_token a\naccess_token b\n",
        "client_id 1\n",
        "access_token\n",
    ] {
        println!("{:?}", Credentials::parse(text));
    }
    expect!(
        r#"
        Ok(Credentials { token: Secret(<secret>) })
        Ok(Credentials { token: Secret(<secret>) })
        Err("missing access_token")
        Err("line 2: access_token given twice")
        Err("line 1: unknown key client_id")
        Err("line 1: expected \"<key> <value>\"")
        "#
    );
}

pub fn authorize() {
    let ok = r#"{"status":"success","data":{"authorized_redirect_uri":"wss://feed.example.test/market-data-feeder/v3/feeds?requestId=r1&code=c1"}}"#;
    let a = parse_authorize(ok).expect("authorize");
    println!(
        "{a:?} host {} port {} tls {}",
        a.url().host,
        a.url().port,
        a.url().tls
    );
    for body in [
        r#"{"status":"error","data":{"authorized_redirect_uri":""}}"#,
        r#"{"status":"success","data":{"authorized_redirect_uri":"https://feed.example.test/x?code=c1"}}"#,
        r#"{"status":"success"}"#,
        "<html>",
    ] {
        println!("{:?}", parse_authorize(body).err());
    }
    expect!(
        r#"
        Authorized(<secret>) host feed.example.test port 443 tls true
        Some("authorize: status error")
        Some("authorize: redirect is not a websocket url")
        Some("authorize: unexpected response")
        Some("authorize: unexpected response")
        "#
    );
}

const SEARCH: &str = r#"{
  "status": "success",
  "data": [
    {"name": "HDFC BANK LTD", "segment": "NSE_EQ", "exchange": "NSE",
     "isin": "INE040A01034", "instrument_key": "NSE_EQ|INE040A01034",
     "exchange_token": "1333", "trading_symbol": "HDFCBANK", "tick_size": 10.0,
     "lot_size": 1, "instrument_type": "EQ", "cas_eligible": true},
    {"name": "HDFC BANK LTD", "segment": "BSE_EQ", "exchange": "BSE",
     "isin": "INE040A01034", "instrument_key": "BSE_EQ|INE040A01034",
     "exchange_token": "500180", "trading_symbol": "HDFCBANK", "tick_size": 5.0,
     "lot_size": 1, "instrument_type": "A"}
  ],
  "meta_data": {"page": {"page_number": 1, "total_pages": 1, "records": 30, "total_records": 2}}
}"#;

pub fn search() {
    let found = parse_search(SEARCH).expect("search");
    for f in &found {
        println!("{} {} {} tick {}", f.segment, f.symbol, f.key, f.tick);
    }
    println!("{:?}", listing(&found, "NSE_EQ", "HDFCBANK", VenueId(3)));
    println!("{:?}", listing(&found, "NSE_EQ", "SBIN", VenueId(3)).err());
    let twice = [found[0].clone(), found[0].clone()];
    println!(
        "{:?}",
        listing(&twice, "NSE_EQ", "HDFCBANK", VenueId(3)).err()
    );
    let zero = SEARCH.replace("10.0", "0");
    println!("{:?}", parse_search(&zero).err());
    println!(
        "{:?}",
        parse_search(r#"{"status":"success","data":[{"segment":"NSE_EQ"}]}"#).err()
    );
    expect!(
        r#"
        NSE_EQ HDFCBANK NSE_EQ|INE040A01034 tick 0.100000000
        BSE_EQ HDFCBANK BSE_EQ|INE040A01034 tick 0.050000000
        Ok(Listing { id: InstrumentId { venue: VenueId(3), symbol: "HDFCBANK" }, key: "NSE_EQ|INE040A01034", tick: Fixed<9>(0.100000000) })
        Some("NSE_EQ SBIN: not found")
        Some("NSE_EQ HDFCBANK: more than one instrument")
        Some("search: NSE_EQ|INE040A01034: tick_size not positive")
        Some("search: 1:48: data[0]: missing field \"instrument_key\"")
        "#
    );
}

pub fn failures() {
    for (status, body) in [
        (
            401,
            r#"{"status":"error","errors":[{"errorCode":"UDAPI100050","message":"Invalid token used to access API","propertyPath":null}]}"#,
        ),
        (
            400,
            r#"{"status":"error","errors":[{"message":"query is required"},{}]}"#,
        ),
        (502, "<html>bad gateway</html>"),
        (429, ""),
    ] {
        println!("{}", failure(status, body));
    }
    expect!(
        r"
        HTTP 401, UDAPI100050: Invalid token used to access API
        HTTP 400, query is required
        HTTP 502
        HTTP 429
        "
    );
}

const OPTIONS: &str = r#"{
  "status": "success",
  "data": [
    {"name": "RELIANCE INDUSTRIES LTD", "segment": "NSE_FO", "exchange": "NSE",
     "expiry": "2026-12-29", "weekly": false, "instrument_key": "NSE_FO|71001",
     "exchange_token": "71001", "trading_symbol": "RELIANCE 1300 CE 29 DEC 26",
     "tick_size": 5.0, "lot_size": 500, "instrument_type": "CE",
     "underlying_key": "NSE_EQ|INE002A01018", "underlying_type": "EQUITY",
     "underlying_symbol": "RELIANCE", "strike_price": 1300.0},
    {"name": "RELIANCE INDUSTRIES LTD", "segment": "NSE_FO", "exchange": "NSE",
     "expiry": "2026-12-29", "weekly": false, "instrument_key": "NSE_FO|71002",
     "exchange_token": "71002", "trading_symbol": "RELIANCE 1300 PE 29 DEC 26",
     "tick_size": 5.0, "lot_size": 500, "instrument_type": "PE",
     "underlying_key": "NSE_EQ|INE002A01018", "underlying_type": "EQUITY",
     "underlying_symbol": "RELIANCE", "strike_price": 1300.0},
    {"name": "RELIANCE INFRA", "segment": "NSE_FO", "exchange": "NSE",
     "expiry": "2026-12-29", "weekly": false, "instrument_key": "NSE_FO|72001",
     "exchange_token": "72001", "trading_symbol": "RELINFRA 262.5 CE 29 DEC 26",
     "tick_size": 5, "lot_size": 1300, "instrument_type": "CE",
     "underlying_key": "NSE_EQ|INE036A01016", "underlying_type": "EQUITY",
     "underlying_symbol": "RELINFRA", "strike_price": 262.5}
  ],
  "meta_data": {"page": {"page_number": 1, "total_pages": 1, "records": 30, "total_records": 3}}
}"#;

pub fn options() {
    let found = parse_options(OPTIONS).expect("options");
    for c in &found {
        println!(
            "{} {} {:?} strike {} expiry {} tick {} of {}",
            c.key, c.symbol, c.right, c.strike, c.expiry, c.tick, c.underlying
        );
    }
    match atm(&found, "NSE_FO", "RELIANCE") {
        Ok((call, put)) => {
            println!("{:?}", call.listing(VenueId(3)));
            println!("{:?}", put.listing(VenueId(3)));
        }
        Err(e) => println!("{e}"),
    }
    println!("{:?}", atm(&found, "NSE_FO", "RELINFRA").err());
    println!("{:?}", atm(&found, "NSE_FO", "SBIN").err());
    println!("{:?}", atm(&found, "BSE_FO", "RELIANCE").err());
    let twice = [found[0].clone(), found[0].clone(), found[1].clone()];
    println!("{:?}", atm(&twice, "NSE_FO", "RELIANCE").err());
    let mut apart = found.clone();
    apart[1].strike = apart[2].strike;
    println!("{:?}", atm(&apart, "NSE_FO", "RELIANCE").err());
    let mut long = found[0].clone();
    "RELIANCE INDUSTRIES 1300 CE 29 DEC 26".clone_into(&mut long.symbol);
    println!("{:?}", long.listing(VenueId(3)).err());
    for body in [
        OPTIONS.replace("\"CE\"", "\"FUT\""),
        OPTIONS.replace("1300.0", "0"),
        OPTIONS.replace("5.0", "0"),
        OPTIONS.replace("\"success\"", "\"error\""),
        r#"{"status":"success","data":[{"segment":"NSE_FO"}]}"#.to_owned(),
    ] {
        println!("{:?}", parse_options(&body).err());
    }
    expect!(
        r#"
        NSE_FO|71001 RELIANCE 1300 CE 29 DEC 26 Call strike 1300.000000000 expiry 2026-12-29 tick 0.050000000 of RELIANCE
        NSE_FO|71002 RELIANCE 1300 PE 29 DEC 26 Put strike 1300.000000000 expiry 2026-12-29 tick 0.050000000 of RELIANCE
        NSE_FO|72001 RELINFRA 262.5 CE 29 DEC 26 Call strike 262.500000000 expiry 2026-12-29 tick 0.050000000 of RELINFRA
        Ok(Listing { id: InstrumentId { venue: VenueId(3), symbol: "RELIANCE 1300 CE 29 DEC 26" }, key: "NSE_FO|71001", tick: Fixed<9>(0.050000000) })
        Ok(Listing { id: InstrumentId { venue: VenueId(3), symbol: "RELIANCE 1300 PE 29 DEC 26" }, key: "NSE_FO|71002", tick: Fixed<9>(0.050000000) })
        Some("NSE_FO RELINFRA: no put")
        Some("NSE_FO SBIN: no call")
        Some("BSE_FO RELIANCE: no call")
        Some("NSE_FO RELIANCE: more than one call")
        Some("NSE_FO RELIANCE: call and put differ in strike or expiry")
        Some("RELIANCE INDUSTRIES 1300 CE 29 DEC 26: not a symbol")
        Some("options: NSE_FO|71001: instrument_type FUT")
        Some("options: NSE_FO|71001: strike_price not positive")
        Some("options: NSE_FO|71001: tick_size not positive")
        Some("options: status error")
        Some("options: 1:48: data[0]: missing field \"instrument_key\"")
        "#
    );
}

pub fn lots() {
    let found = parse_options(OPTIONS).expect("options");
    for c in &found {
        println!("{} lot {}", c.symbol, c.lot);
    }
    println!("{:?}", found[1].instrument(VenueId(3)));
    let mut long = found[0].clone();
    "RELIANCE INDUSTRIES 1300 CE 29 DEC 26".clone_into(&mut long.symbol);
    println!("{:?}", long.instrument(VenueId(3)).err());
    for body in [
        OPTIONS.replace("\"lot_size\": 500,", "\"lot_size\": 0,"),
        OPTIONS.replace("\"lot_size\": 500,", ""),
    ] {
        println!("{:?}", parse_options(&body).err());
    }
    expect!(
        r#"
        RELIANCE 1300 CE 29 DEC 26 lot 500.000000000
        RELIANCE 1300 PE 29 DEC 26 lot 500.000000000
        RELINFRA 262.5 CE 29 DEC 26 lot 1300.000000000
        Ok(Instrument { id: InstrumentId { venue: VenueId(3), symbol: "RELIANCE 1300 PE 29 DEC 26" }, kind: Option { strike: Fixed<9>(1300.000000000), right: Put }, tick: Fixed<9>(0.050000000), lot: Fixed<9>(500.000000000), min_qty: Fixed<9>(500.000000000), value: Linear(Fixed<9>(1.000000000)), margin: Premium, base: "RELIANCE", quote: "INR", settle: "INR", expiry: None })
        Some("RELIANCE INDUSTRIES 1300 CE 29 DEC 26: not a symbol")
        Some("options: NSE_FO|71001: lot_size not positive")
        Some("options: 9:61: data[0]: missing field \"lot_size\"")
        "#
    );
}

pub fn names() {
    for (underlying, right) in [
        ("RELIANCE", Right::Call),
        ("M&M", Right::Put),
        ("BAJAJ-AUTO", Right::Call),
        ("", Right::Call),
        ("TWO WORDS", Right::Call),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZ", Right::Put),
    ] {
        let id = atm_id(VenueId(3), underlying, right);
        let back = id.as_ref().and_then(atm_name);
        println!(
            "{underlying:?} {right:?}: {:?} back {back:?}",
            id.map(|i| i.symbol)
        );
    }
    for symbol in [
        "RELIANCE",
        "RELIANCE 1300 CE 29 DEC 26",
        "RELIANCE ATM",
        "RELIANCE ATM FUT",
        " ATM CE",
        "RELIANCE ATM CE X",
    ] {
        let id = InstrumentId {
            venue: VenueId(3),
            symbol: Symbol::new(symbol).expect("symbol"),
        };
        println!("{symbol:?}: {:?}", atm_name(&id));
    }
    for (underlying, expiry) in [
        ("M&M", "current_month"),
        ("RELIANCE", "2026-12-29"),
        ("A B", "current_month"),
        ("RELIANCE", "next month"),
    ] {
        println!("{:?}", options_target(underlying, "NSE", expiry));
    }
    expect!(
        r#"
        "RELIANCE" Call: Some("RELIANCE ATM CE") back Some(("RELIANCE", Call))
        "M&M" Put: Some("M&M ATM PE") back Some(("M&M", Put))
        "BAJAJ-AUTO" Call: Some("BAJAJ-AUTO ATM CE") back Some(("BAJAJ-AUTO", Call))
        "" Call: None back None
        "TWO WORDS" Call: None back None
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ" Put: None back None
        "RELIANCE": None
        "RELIANCE 1300 CE 29 DEC 26": None
        "RELIANCE ATM": None
        "RELIANCE ATM FUT": None
        " ATM CE": None
        "RELIANCE ATM CE X": None
        Ok("/v2/instruments/search?query=M%26M&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=current_month&atm_offset=0&records=30")
        Ok("/v2/instruments/search?query=RELIANCE&exchanges=NSE&segments=FO&instrument_types=CE,PE&expiry=2026-12-29&atm_offset=0&records=30")
        Err("options: A B: only letters, digits, - and & are supported")
        Err("options: next month: not an expiry")
        "#
    );
}

const CANDLES: &str = r#"{"status":"success","data":{"candles":[
  ["2026-12-16T09:30:00+05:30",1301.5,1304,1300.05,1303.2,182340,0],
  ["2026-12-16T09:15:00+05:30",1298,1302.75,1296.4,1301.5,412118,0],
  ["2026-12-15T15:15:00+05:30",1295.1,1299,1294.85,1298.3,655021,0]]}}"#;

pub fn candles() {
    for c in parse_candles(CANDLES).expect("candles") {
        println!(
            "{} open {} high {} low {} close {} volume {}",
            c.start, c.open, c.high, c.low, c.close, c.volume
        );
    }
    println!(
        "{:?}",
        parse_candles(r#"{"status":"success","data":{"candles":[]}}"#)
    );
    for body in [
        CANDLES.replace("\"success\"", "\"error\""),
        r#"{"data":{"candles":[]}}"#.to_owned(),
        r#"{"status":"success","data":{}}"#.to_owned(),
        r#"{"status":"success","data":{"candles":[7]}}"#.to_owned(),
        r#"{"status":"success","data":{"candles":[["2026-12-16T09:30:00+05:30",1,2]]}}"#.to_owned(),
        CANDLES.replace("09:30:00+05:30", "09:30:00+00:00"),
        CANDLES.replace("2026-12-16T09:30", "2026-13-16T09:30"),
        CANDLES.replace("2026-12-16T09:30", "2026-12-16 09:30"),
        CANDLES.replace("1300.05", "0"),
        CANDLES.replace("1300.05", "1302"),
        CANDLES.replace("1304,", "1303,"),
        CANDLES.replace("182340", "1.5"),
        CANDLES.replace("1303.2", "\"1303.2\""),
        "<html>".to_owned(),
    ] {
        println!("{:?}", parse_candles(&body).err());
    }
    expect!(
        r#"
        2026-12-15T09:45:00.000000000Z open 1295.100000000 high 1299.000000000 low 1294.850000000 close 1298.300000000 volume 655021
        2026-12-16T03:45:00.000000000Z open 1298.000000000 high 1302.750000000 low 1296.400000000 close 1301.500000000 volume 412118
        2026-12-16T04:00:00.000000000Z open 1301.500000000 high 1304.000000000 low 1300.050000000 close 1303.200000000 volume 182340
        Ok([])
        Some("candles: status error")
        Some("candles: no status")
        Some("candles: no data.candles")
        Some("candles: row 0: not an array")
        Some("candles: row 0: timestamp or volume missing")
        Some("candles: row 0: timestamp 2026-12-16T09:30:00+00:00")
        Some("candles: row 0: timestamp 2026-13-16T09:30:00+05:30")
        Some("candles: row 0: timestamp 2026-12-16 09:30:00+05:30")
        Some("candles: row 0: price not a positive number")
        Some("candles: row 0: high and low do not hold the rest")
        Some("candles: row 0: high and low do not hold the rest")
        Some("candles: row 0: volume 1.5")
        Some("candles: row 0: price not a positive number")
        Some("candles: 1:1: unexpected '<'")
        "#
    );
}

expect_test::main!(
    credentials,
    authorize,
    search,
    options,
    failures,
    lots,
    names,
    candles
);
