# First live session

- STATUS: OPEN
- PRIORITY: 90
- TAGS: probe

Run bookview against Upstox in market hours (09:15-15:30 IST). Confirm the
authorize path is v3, the first messages are market_info then initial_feed,
tick_size is in paise (HDFCBANK on NSE should read 0.05 or 0.10), and how
often full mode sends depth. Capture the close code for an expired token.

Measured on 2026-12-10, three 60-second bookview runs (11:59, 12:03 and
12:10 IST; the last with ten stocks on one connection):

- Authorize: the v3 path returned a feed URL and the feed connected, all runs.
- First messages: market_info, then initial_feed, then live_feed, all runs.
- Tick: 0.05 for HDFCBANK and ITC; 0.10 for RELIANCE, ICICIBANK, INFY, TCS,
  SBIN, AXISBANK, LT and BHARTIARTL.
- Transit: receive time minus the message currentTs, median 6 to 12 ms,
  largest 77 ms.
- Depth: in the 12:03 and 12:10 runs the depth of a stock changed once a
  second (half of the gaps between 1.00 and 1.10 s) for nine of ten stocks.
  In the 11:59 run HDFCBANK depth changed every 5.2 to 5.4 s, and ITC did the
  same in the 12:10 run while the other nine were on one second. Cause of the
  five-second cadence not known.
- Between depth changes the feed sends updates whose last trade time moved
  and whose depth is repeated: 26 of 39 HDFCBANK packets in the 11:59 run.

Still open: the close code for an expired token.
