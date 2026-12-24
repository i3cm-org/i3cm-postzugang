# 0014 — A sign-in is an object of its own

- Status: accepted
- Date: 2026-12-24

## Context

Work for a drone is normally marked on the object it concerns: a module attaches a type to the object, the drone finds it through a named filter and takes it off when the work is done. A sign-in is work for the drone as well, and it concerns a connection. It is nevertheless stored as a separate object, `postzugang:SignIn`.

## Decision

1. A sign-in stays an object of its own, in the own room of the person who asked for it. The connection stays in the room where it was created.
2. Only this person, administrators and the drone can read the device code.
3. The drone finds open sign-ins through the named filter `signInsOpen`. There is no queue.

## Alternatives considered

- **A type attached to the connection that also holds the code:** a connection lies in a room several people may read. Rights hold per type and room, so the code could not be limited to the one person who signs in.
- **A type attached to the connection for the work, and a private object for the code:** there would still be two objects, and two states to keep in step.

## Consequences

- A connection can have many sign-ins over time, each with its own person, time limit and result. A renewal that fails does not change a working connection.
- Finished sign-ins remain until the connection is removed.
