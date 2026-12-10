## Release v0.1.0

- `Feed`: Market Data Feed V3 adapter in full mode; depth quotes become
  `MarketEvent::Book` snapshots stamped with `currentTs`.
- `Api`: market data feed authorize (single-use `Authorized` URL, never
  shown) and instrument search.
- `Api::options`, `parse_options`, `atm`, `Contract`: the at-the-money call
  and put of an underlying for an expiry, from instrument search.
- `Credentials`: access token file, mode 600 in a 700 directory.
