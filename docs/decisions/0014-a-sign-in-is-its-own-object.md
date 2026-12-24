# 0014 — A sign-in is an object of its own

- Status: accepted
- Date: 2026-12-24

## Context

Work for a drone can be marked on the object it concerns: a module attaches a type to the object, the drone finds it and takes it off when the work is done. A sign-in is work for the drone as well, and it concerns a connection. It is nevertheless stored as a separate object, `postzugang:SignIn` (see [0002](0002-device-code-sign-in.md) for the device code and [0008](0008-connections-live-in-rooms.md) for the room of a connection). This record says why.

## Decision

1. A sign-in stays an object of its own, in the own room of the person who asked for it. The connection stays in the room where it was created.
2. Apart from the module itself, only this person, administrators and the drone can read the device code.
3. The drone finds open sign-ins by their status: `wartet` to start them, `angefordert` and `code` to end those a former run left behind. There is no queue.

## Alternatives considered

- **A type attached to the connection that also holds the code:** a connection lies in a room several people may read. The module gives read rights per type, at most narrowed by a condition on the room. Whoever may read the attached type in that room would see the code, not only the one person who signs in.
- **A type attached to the connection for the work, and a private object for the code:** there would still be two objects, and one more state to keep in step.

## Consequences

- A connection can have many sign-ins over time, each with its own person, time limit and result.
- Connection and sign-in each carry a state; the operations change both in one order.
- While a renewal runs, the connection is in `anmeldung`: fetching pauses and deposits fail. A renewal that fails puts the connection back into the state it had. Its token and generation stay.
- The module keeps one room per person for the sign-ins of that person.
- The code is cleared when a sign-in ends. Status, time and result remain until the connection is removed.
