# Trades in the feed

- STATUS: OPEN
- PRIORITY: 80
- TAGS:

The feed emits books only. Emit MarketEvent::Trade, so a stop or a trail can
trigger off a trade and a resting paper order fills when a trade reaches its
price. Design first: which fields of a feed message carry the last trade, and
how a repeat of the same trade is told from a new one; both to be checked on a
live session.

Needed by matcher task 20261210-420003 and venue_paper task 20261210-430003.
