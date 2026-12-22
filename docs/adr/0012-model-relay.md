# 0012. The model relay

## Context

Four of the six roles may use no network, and the sandbox has to enforce that (G2). A real model
still has to reach its provider from inside the step. Giving such a step the open network would
make "none" untrue; giving it no network leaves only the practice agent.

## Decision

A step whose role has no network, and whose agent program names hosts it must reach, is put on a
private network with no way out. Beside it runs a relay: the same step image, started as
`mandalia relay --listen ADDRESS --from NETWORK --allow NAME[:PORT]...`, on that network and on an open one.
The step is pointed at it with `HTTPS_PROXY`. The server is `wire::relay`.

It does one thing, `CONNECT`, to an exact name and port of the list the adapter declares (port 443
unless said). Everything else is refused with a plain status and counted: another method, another
name, another port, an address written where a name belongs, a request head that is too long or too
slow, and a name that gives a loopback, private, link-local, shared, multicast or reserved
address. It looks a name up once and connects to what it checked, so a second answer from the name
server cannot move the tunnel somewhere else. It has ceilings on open connections, on the head and
on a silent or stalled tunnel.

`--allow-private` lets a name point inside the local network. It is there for tests with a stand-in
provider; nothing that runs real work passes it.

The runner sets this up for each such step (`ContainerEngine::open_relay`): the private network
is internal and gives the computer itself no address on it, which needs engine 28 or newer (an
older one would take no notice, so such a step is refused there); the relay is
on the engine's ordinary network and joins the private one under the name `relay`; the step is
made on the private network only. Relay and network carry the labels of the attempt. The relay is
stopped and both are removed after the step, its refusals and its count go into the step's record,
and the clearing up that removes left containers removes left networks too. A step with an open
network keeps it and has no relay; a step whose program names no host has no network at all.
A relay that is found ended when its step is over makes a step that got nowhere the computer's
failure and not the agent's.

## Consequence

The model can be reached while nothing else can. The limits of this are worth saying plainly:

- It is a relay for the model, not the allow list of outgoing traffic of a project (B6). That
  stays in the backlog.
- It cannot see what passes: the connection is encrypted from the step to the provider. Whatever
  the step may read, it can send to the listed provider. It does not check that the encrypted
  greeting names the same host as the request, so a provider that shares its addresses with other
  sites could be asked for one of them.
- Its log holds names, ports and counts only, never a header or a byte of what passed.
- It serves only callers from its step's private network, whose addresses the runner reads from
  the engine and gives it (`--from`). Anyone else who reaches it, such as a container with an open
  network, is hung up on without an answer and counted. No key is asked for.
- The engine has a limited number of private networks; steps at once stay far below it.
