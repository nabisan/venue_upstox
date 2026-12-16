# Subscribe and Unsubscribe on command

- STATUS: CLOSED
- PRIORITY: 80
- TAGS:

The feed subscribes a fixed listing when the link comes up and ignores
Command::Subscribe and Command::Unsubscribe. A strategy that needs the book of
an option has to be able to ask for it: send sub and unsub for that key,
resend the live set after a reconnect, and take the key and tick from a
contract table filled by Api::options.

2026-12-11: chosen to do. venue_paper task 20261211-430007 lists the
instrument on the paper venue.

2026-12-16: done in v0.3.0. A listed instrument is switched on and off by
command. A subscribe for an at-the-money name asks instrument search through
the shell's fetch, so the answer is a recorded input; the option is announced
as an instrument with its lot and subscribed. Live check on INFY, 13:40 IST:
the instrument came 90 ms after the ask and its first book 180 ms after; no
frame named the key in the 15 s after unsub (29 frames); the book came back
37 ms after subscribing again; an unknown underlying gave a gap.

2026-12-16, later: a capture's link stayed open and silent for 19 minutes
after the machine's address changed, and nothing noticed. `Feed::quiet(limit)`
closes a link with no frame for the limit; the shell connects again and the
feed subscribes what is on. Live on one stock with a 10 s limit: closed 10 s
after its last frame, up again 0.2 s later, books again after a subscribe.
The longest wait between two frames measured that day: 0.27 s with 150 keys,
0.54 s with 50.
