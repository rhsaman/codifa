---
name: Docker MCP
description: Use the docker-mcp connector — list and inspect containers, images and volumes, read a container's logs, and run docker CLI/gateway commands through the mcp__docker-mcp__* tools.
match_keywords: docker, container, containers, image, images, volume, volumes, dockerfile, compose, docker ps, docker logs
---

# Docker MCP (containers through the docker-mcp connector)

The plugin named `docker-mcp` carries ONE connector (an MCP server started with
`docker mcp gateway run`) and this skill. Naming the plugin — `/docker-mcp …`, or
`load_plugin` with `slug=docker-mcp` — attaches both: the connector's tool
schemas and this guide. The tools arrive under the prefix
`mcp__docker-mcp__`.

## What the connector is for

Everyday container work on THIS machine: see what is running, look at a
container's logs, start/stop/restart it, list images and volumes, and inspect a
Dockerfile or a compose file before changing it. Prefer these tools over
`run_terminal` for `docker` subcommands — the connector answers as structured
data, and the shell is reserved for work no tool owns.

## Before you call a tool

1. Check the connector is alive: `docker info` / a container listing tool is the
   cheap probe. An empty result with no error means the daemon answered and
   there is simply nothing there.
2. Act on NAMES and IDs you actually read this turn — never one you guessed from
   memory or from the user's spelling. Docker IDs are hex prefixes; pass the
   short ID the listing returned.
3. One call per question. Listing first and inspecting only the rows that matter
   is cheaper than inspecting every container.

## What you may and may not do

- Reading (list, inspect, logs, stats) is always safe. Do it without asking.
- MUTATING calls — `stop`, `restart`, `rm`, `rmi`, prune, `run` a new container —
  change the user's machine. Say what you are about to do and why; a container
  this turn did not create is never removed, pruned or force-stopped on your own
  initiative.
- `docker` commands run through the connector may only reach the places the
  gateway is configured for. If a tool call is refused, report the refusal
  verbatim instead of working around it with a shell command.

## Reading a result

- A container row carries id, image, state, status and ports: quote the NAME and
  the STATE, not the whole row.
- Logs come back raw. Trim to the lines that explain the state you were asked
  about, and say which container they came from.
- State the outcome in one sentence ("`api` is running, exit code 0 since start"),
  and name the tool you used only if the user has to repeat the call.

## When the connector is unreachable

A quarantined or disabled connector has no `mcp__docker-mcp__*` tools in this
turn. Say so in one line and point at the cause you can see (the plugin's switch
in Settings, or a quarantined connector that will retry), instead of falling
back to shell `docker` calls and pretending the connector answered.
