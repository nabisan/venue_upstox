# Trades in the feed

- STATUS: CLOSED
- PRIORITY: 80
- TAGS:

The feed emits books only. Emit MarketEvent::Trade, so a stop or a trail can
trigger off a trade and a resting paper order fills when a trade reaches its
price. Design first: which fields of a feed message carry the last trade, and
how a repeat of the same trade is told from a new one; both to be checked on a
live session.

Needed by matcher task 20261210-420003 and venue_paper task 20261210-430003.

Done in v0.2.0. The last trade is `ltpc` of the market entry; a trade is new
when `ltt` moves forward. Measured on four stock sessions and one option
capture: `ltt` moved forward in 24,839 and 1,043 messages. The quantity is
`ltq`; volume the feed does not price (the step of `vtt` beyond `ltq`) is left
out.
