# Subscribe and Unsubscribe on command

- STATUS: OPEN
- PRIORITY: 80
- TAGS:

The feed subscribes a fixed listing when the link comes up and ignores
Command::Subscribe and Command::Unsubscribe. A strategy that needs the book of
an option has to be able to ask for it: send sub and unsub for that key,
resend the live set after a reconnect, and take the key and tick from a
contract table filled by Api::options.

2026-12-11: chosen to do. venue_paper task 20261211-430007 lists the
instrument on the paper venue.
