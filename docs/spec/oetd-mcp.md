# oetd MCP server

Layer L2. Status: **spec + implemented**, 2026-10-26 (board evidence: §5).

An MCP server on the device lets an agent (Claude Code, or any MCP client) drive the platform: read
the device state, write and render screen layouts, run apps, manage SSH. It is a client of
`/run/oetd.sock` like any app: **every tool is one socket request**, so it can do nothing the socket
API does not offer, and nothing outside its fixed tool list.

## 1. Running it

- It is `oetd mcp`, a process of the oetd binary (`oetd/src/mcp.rs`). oetd starts it, and restarts it
  1 s after any exit, **only while `oet-data/oetd/mcp.conf` holds a token**. It is off by default.
- Requests, on the socket only. The editor's CGI does not pass `mcp`, and no MCP tool sends it:

| Request | Reply / effect |
| --- | --- |
| `mcp get` | `{"ok":true,"value":{"enabled":…,"port":8080},"running":…}` |
| `mcp token` | makes a new 128-bit token (`/dev/urandom`), saves it in `mcp.conf` (0600), starts or restarts the server: `{"ok":true,"token":"<32 hex>"}`. The token is shown **only in this reply**; a new one replaces the old one |
| `mcp off` | deletes `mcp.conf` and stops the server |

- State: `OETD mcp {"enabled":…,"port":8080}`.
- The console shows `OETD mcp listening on :8080` when it starts.

## 2. HTTP

MCP **Streamable HTTP** at `http://<board>:8080/mcp`:

- `POST /mcp` with one JSON-RPC 2.0 message:
  - a request gets `200` with one JSON response (`Content-Type: application/json`);
  - a notification or a response gets `202`, with no body;
  - a body that is not JSON gets `400` with error `-32700`.
- `GET` and `DELETE` get `405`: the server opens no SSE stream and keeps no session.
- **Auth:** `Authorization: Bearer <token>`, or `401` with `WWW-Authenticate: Bearer`. The token
  comparison takes the same time wherever it differs.
- **LAN only**, like the editor: a peer outside 10/8, 172.16/12, 192.168/16 and 127/8 gets `403`.
- Bodies over 4 MiB get `413`. One exchange per connection (`Connection: close`).
- Plain HTTP: the token crosses the LAN in the clear, as the editor's password does.

Methods: `initialize`, `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read`.
`initialize` answers the client's `protocolVersion` when it is 2024-11-05, 2025-03-26, 2025-06-18 or
2025-11-25 (otherwise 2025-11-25), and gives short `instructions` about the device.

## 3. Tools

All parameters are strings. A tool's reply is oetd's JSON reply as text; `isError` is true when it is
`{"ok":false,…}` or when the socket fails.

| Tool | Socket request |
| --- | --- |
| `device_describe` | `describe` |
| `device_get` / `device_set` | `get {id}` / `set {id} {value}` |
| `ui_get`, `ui_save`, `ui_reset`, `ui_vars`, `ui_images` | `ui get`, `ui save`, `ui reset`, `ui vars`, `ui images` |
| `ui_check` / `ui_preview` | `ui check {text}` / `ui preview {text}` |
| `ui_render` | `ui render [page=…] {text}` → **an image content, `image/png`**, 600×1024 |
| `ui_page` | `ui page [{name}]` |
| `ui_var` | `ui var {name} {text}` |
| `ui_image_upload` | `ui image {name} {base64}` |
| `app_list`, `app_stop` | `app list`, `app stop` |
| `app_install`, `app_start`, `app_remove`, `app_logs` | `app … {path or name}` |
| `app_msg` / `app_msgs` | `app msg {name} {to} {text}` / `app msgs {name} {to} {after}` |
| `ssh_get`, `ssh_keys`, `ssh_on`, `ssh_off` / `ssh_key` | `ssh …` / `ssh key {key}` |

- Layout text (`text`) is escaped into one line as `ui` text; the agent sends the layout as is.
- Other values may not hold a line break, and only the last one may hold spaces, so a value can never
  add a word or a second request.
- `ui_render` without `text` draws the layout on screen, on its current page, with the current
  variables. The camera band is black (the render does not read the camera).
- The PNG is RGB 8-bit, compressed with fixed-Huffman deflate whose only matches are pixel repeats
  (no crate). A flat layout is a few tens of KB.
- Not exposed: `editor`, `mcp`, `service` (binary installs) and `stream` (binary). They stay on the
  console and the socket.

## 4. Resources

| URI | Content |
| --- | --- |
| `oet://spec/ui` | [oetd-ui.md](oetd-ui.md), embedded in the binary at build time |
| `oet://spec/apps` | [oetd-apps.md](oetd-apps.md), embedded likewise |
| `oet://state/<id>` | `get <id>`, for every id of `describe` |

Both spec files are therefore oetd build inputs, pinned in `locks/oet213h-platform.json`.

No `subscribe` and no notifications: state changes are read again. To add when an agent needs to wait
on an event (a tap, an RFID tag).

## 5. Connecting Claude Code

```sh
echo "mcp token" | nc -U /run/oetd.sock          # on the console or over SSH
claude mcp add --transport http oet http://<board>:8080/mcp --header "Authorization: Bearer <token>"
```

## 6. Evidence

Host: `cargo test --manifest-path oetd/Cargo.toml`, the `mcp::tests` tests:
- `json_round_trip`;
- `requests_from_templates`: a line break or a space in the wrong place is refused;
- `png_inflates`: Python's zlib inflates the IDAT to the exact rows;
- `rpc_and_http`: 401 without the token or with a wrong one, 200 with it, 400 on bad JSON;
- `control_without_oet_data`.

Board: RAM image `build/oet213h-1793042199-ram`, 14,030,152 B (under the 16 MiB limit; +45 KB for the
server and the two embedded specs).

- First image (`oet213h-1793041724-ram`), fresh boot: `OETD mcp {"enabled":false,…}`; `:8080` refuses
  connections. `mcp token` → `{"ok":true,"token":"5178…"}`, then from the host:

  ```text
  POST, no token: 401 · wrong token: 401 · with the token: {"jsonrpc":"2.0","id":1,"result":{}} 200 · GET: 405
  tools/list → 27 tools
  device_get {"id":"temp\nmcp off"} → isError: id: "temp\nmcp off" is not allowed here
  resources/read oet://state/temp → {"ok":true,"id":"temp","value":{"celsius":46.9}}
  ```

  `ui_render` without text failed on the built-in layout (`page: not a page name`): it has no pages and
  `ui page` gives `""`. Fixed (an empty page = none) in the second image.
- Second image, fresh boot with the token on oet-data: `OETD mcp listening on :8080` before `OETD ready`.
  - `ui_render` (no text): `image/png` 600×1024 RGB, **66,183 B** (88 KB of JSON) in 0.3 s. Python's
    zlib inflates it to 1,844,224 B = 1024 × (1 + 600 × 3). The image is the platform tile screen.
  - **Claude Code 2.1.310**, `claude -p --mcp-config` with `{"type":"http","url":"http://<board>:8080/mcp",
    "headers":{"Authorization":"Bearer …"}}` (same as `claude mcp add --transport http … --header`),
    using only the oet tools:
    - it listed 27 tools; `device_get temp` → `{"celsius":47.2}`;
    - `ui_check` then `ui_render` of a 4-line layout: "Hello from MCP" in white on #203040;
    - `ui_preview` → `ui_get` source `preview`; `ui_reset`;
    - `app_list` (hello), `app_start hello` → `ui_get` source `app:hello`, `app_logs` `["hello started"]`,
      `app_stop` → `ui_get` source `/run/data/oetd/ui.conf`, saved.
  - On the console afterwards: `mcp get` → `"running":true`, `/usr/sbin/oetd mcp` pid 764, no
    `hello.sh` left, oet-data `ro`.
  - `mcp off` → `{"ok":true}`, `mcp.conf` gone, no `oetd mcp` process, `:8080` refuses connections.
