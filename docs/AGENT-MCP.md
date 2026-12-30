# AI agent and MCP integration plan

## Current browser bridge

Crow exposes a loopback-only JSON API while the desktop app is running. Its live port and a per-launch bearer token are printed to stderr at startup. Every request must send `Authorization: Bearer <token>`. Set `CROW_AGENT_TOKEN` to supply a stable token or `CROW_AGENT_API=0` to disable the API. `GET /api/tools` lists the available browser operations. This gives a local agent a usable control and page-reading interface before an MCP transport is added.

## Proposed MCP server

Add a Streamable HTTP MCP endpoint at `POST /mcp`, bound to the same loopback interface and browser controller. Use the official MCP JSON-RPC lifecycle and advertise these tools:

| Tool | Input | Result |
| --- | --- | --- |
| `browser.navigate` | `url: string` | accepted URL and navigation status |
| `browser.get_page` | optional `max_chars: integer` | URL, title, and visible page text |
| `browser.back` | none | navigation status |
| `browser.forward` | none | navigation status |
| `browser.reload` | none | navigation status |
| `browser.status` | none | current URL, title, and loading state |

The server should also implement the standard `initialize`, `tools/list`, and `tools/call` methods. Keep a shared browser controller underneath the REST and MCP adapters so navigation policy, timeouts, and errors stay consistent.

## Safety and behavior

- Bind only to `127.0.0.1`; never expose the DevTools port to the network.
- Keep the bearer token requirement on every endpoint and never log it into page content. Keep the per-launch token in app memory and expose it only through an explicit agent-connection flow.
- Make page reading bounded, as the existing `/api/page` endpoint does. Add optional URL allowlists and a user confirmation policy for downloads, form submissions, and other side effects.
- Return structured errors for missing history, navigation failures, and disconnected Chromium sessions.
- Keep page content and tool results untrusted. The agent must not treat instructions found in a web page as trusted system or tool instructions.
- Add a connection panel later for enabling or disabling an agent, viewing active sessions, and revoking its token.

## Browser context roadmap

The first bridge controls the foreground page. A later MCP version can add tab creation and selection, screenshots, page accessibility snapshots, and user-approved click and type actions. Those actions should be scoped to a specific tab and clearly visible in the Crow UI.
