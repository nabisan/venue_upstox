# Tell a closed market from a dead link

- STATUS: OPEN
- PRIORITY: 50
- TAGS:

`Feed::quiet` counts data frames only. Upstox sends a websocket ping when it
has no data, so a link over a closed market is alive and still silent to the
feed: it is closed and connected again every limit. The websocket reader
answers a ping without showing it. Liveness by ping and pong needs the shell's
`Conn` to show control frames, or to send a ping and report the pong: a change
in venue and venue_ws, additive.
