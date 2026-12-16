## Unreleased

## Release v0.3.0

- `Feed` acts on `Command::Subscribe` and `Command::Unsubscribe`. A listed
  instrument is switched on with `sub` and off with `unsub`; a link up
  subscribes the instruments that are on. Messages for an instrument that is
  off are dropped, and its first message after it is switched on sets the
  trade baseline again.
- `Feed::with(listings, Lookup)`: a subscribe for a name built by `atm_id`
  (`INFY ATM CE`) asks instrument search for the at-the-money option of the
  underlying through `Out::request`. The answer adds the listing, emits
  `Event::Instrument` (option kind, strike, right, lot, tick, no expiry time)
  and subscribes it. An answer that fails, a name that is not understood and
  a full feed emit `MarketEvent::Gap` for the key asked.
- `Contract.lot` from `lot_size`, `Contract::instrument`, `atm_id`,
  `atm_name`, `options_target`.
- `Api::candles`, `Api::today`, `parse_candles`, `Candle`: Historical Candle
  V3 in minutes, oldest first, start times converted from IST.
- `Fetcher`: `venue::shell::Fetch` over an `Api`.
- `Feed::quiet(limit)`: a link with no frame for `limit` is closed with
  `Why::Heartbeat`, so the shell connects again. Unset, a silent link is kept.

## Release v0.2.0

- `Feed` emits `MarketEvent::Trade` from the last trade of a market entry
  (`ltpc`), before the entry's book. A trade is new when its time (`ltt`) is
  past the last one met for that instrument; the first entry after a link up
  sets the baseline and emits none. Price is `ltp` rounded to the tick,
  quantity `ltq`, id `ltt` in milliseconds, no aggressor, venue time `ltt`.
  An entry with no `ltq` emits none.
- Faults: `ltpc: negative quantity`, `ltpc: price not positive`,
  `ltt out of range`.

## Release v0.1.2

- Depend on venue v0.4.0. `CAPS.kinds` says `stop: false` and `trail: false`:
  the adapter is a feed.

## Release v0.1.1

- Depend on async_http v0.1.2, async_ssl v0.1.1, async_unix v0.3.1 and
  async_websocket v0.1.1. async_unix v0.3.1 bounds an idle wait by the time
  left to the nearest alarm.

## Release v0.1.0

- `Feed`: Market Data Feed V3 adapter in full mode; depth quotes become
  `MarketEvent::Book` snapshots stamped with `currentTs`.
- `Api`: market data feed authorize (single-use `Authorized` URL, never
  shown) and instrument search.
- `Api::options`, `parse_options`, `atm`, `Contract`: the at-the-money call
  and put of an underlying for an expiry, from instrument search.
- `Credentials`: access token file, mode 600 in a 700 directory.
