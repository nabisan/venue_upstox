# First live session

- STATUS: OPEN
- PRIORITY: 90
- TAGS: probe

Run bookview against Upstox in market hours (09:15-15:30 IST). Confirm the
authorize path is v3, the first messages are market_info then initial_feed,
tick_size is in paise (HDFCBANK on NSE should read 0.05 or 0.10), and how
often full mode sends depth. Capture the close code for an expired token.
