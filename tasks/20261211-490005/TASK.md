# Move to venue v0.4.0

- STATUS: CLOSED
- PRIORITY: 70
- TAGS: release

venue v0.4.0 adds stop and trailing orders and `OrderEvent::Triggered` (its
task 20261206-280004). The pin moves from v0.3.1. `CAPS`
gains `stop: false` and `trail: false`; the adapter is a feed and places no
orders. make check passes.
