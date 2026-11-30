# FrixMCP

An MCP server that lets an AI assistant read the state of a FRITZ!Box router: connected devices, Wi-Fi networks, mesh, bandwidth, WAN status, logs. Written in Rust, read-only.

Ask Claude "who is connected right now?" or "why is the internet slow?" and it answers from your router's live data instead of you digging through the AVM web interface.

- **Read-only.** No tool changes anything on the router. Every action of the router's 35 TR-064 services is classified, and anything that writes is denied by the policy in `frix-core`.
- **No secrets in files.** The router password lives in the system keyring: macOS Keychain, Windows Credential Manager, or Linux Secret Service.
- **Pinned TLS.** The server talks to the router only over HTTPS on its TR-064 port and accepts only the certificate whose SHA-256 fingerprint you configured.
- **Nothing exposed.** The server speaks MCP over stdio; it opens no network port.

Tested on a FRITZ!Box 7590 with FRITZ!OS 8.25. Other models with TR-064 probably work, but are not tested.

## Requirements

- macOS with Keychain, Windows with Credential Manager, or Linux with a running Secret Service (such as GNOME Keyring or KWallet) and `/usr/bin/secret-tool` (`libsecret-tools` on Debian/Ubuntu). macOS and Windows use the native keyring without a subprocess.
- Rust 1.88 or newer (`rustup`).
- A FRITZ!Box with "Access for applications" (TR-064) enabled: Home Network → Network → Network Settings.
- An MCP client, for example Claude Desktop or Claude Code.

## Install

```sh
cargo install --locked --git https://github.com/SpatariuRares/FrixMCP --tag v0.2.0 frix-mcp
```

This puts `frix-mcp` in `~/.cargo/bin` on macOS/Linux, or `frix-mcp.exe` in `%USERPROFILE%\.cargo\bin` on Windows, with the default Cargo configuration.

Windows support is included in v0.2.0, but the Credential Manager setup has not yet been verified end to end on Windows with a real router.

## Setup

**1. Create a dedicated router user.** In the FRITZ!Box web interface: System → FRITZ!Box Users → Add User.

- Name it, for example, `frixmcp`, and give it a generated password (`openssl rand -base64 24`).
- Grant only the "FRITZ!Box Settings" right, and leave "Access from the internet" unchecked.

FRITZ!OS also grants the Phone, Dial, Smart Home and App rights together with "FRITZ!Box Settings", and they cannot be removed. The read-only policy is what limits the server, not the router account.

**2. Store the password in the keyring.** Use the Router Account password and the same account name as `username` in the config.

On macOS:

```sh
security add-generic-password -s FrixMCP -a frixmcp -w
```

macOS may ask you to allow FrixMCP to read an existing item on first access.

On Windows, open **Credential Manager → Windows Credentials → Add a generic credential** as the Windows user who will run FrixMCP. Set the address to `FrixMCP/<username>` (for example, `FrixMCP/frixmcp`), the user name to the Router Account name, and the password to the Router Account password.

On Linux:

```sh
secret-tool store --label=FrixMCP service FrixMCP account frixmcp
```

Existing Linux entries using `service FrixMCP account <username>` still work. No Linux keyring migration is needed for v0.2.0.

**3. Read the router's certificate fingerprint** from a shell with OpenSSL and network access to the router. On Windows, you can run this from WSL or another machine on the same network:

```sh
openssl s_client -connect 192.168.178.1:49443 </dev/null 2>/dev/null \
  | openssl x509 -noout -fingerprint -sha256
```

**4. Write the config** at `~/.config/frixmcp/config.toml` on macOS/Linux. On Windows, save it where you prefer and pass that path explicitly with `--config`:

```toml
host = "192.168.178.1"
username = "frixmcp"
# hide_serial_number = true   # get_system_info omits the serial number
# language = "it"             # startup errors, help and summary on stderr: "en" (default) or "it"

[tls]
mode = "pin"
pinned_sha256 = "AB:CD:..."   # the fingerprint from step 3
```

Unknown keys are an error. Command-line flags override the file: run `frix-mcp --help`.

`language` only changes what you read on stderr. What the model reads (tool descriptions and tool errors) is always English.

**5. Add the server to your MCP client.** For Claude Code, create `.mcp.json` in the folder you work from (or add the same entry to Claude Desktop's `claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "frix": {
      "command": "/Users/<you>/.cargo/bin/frix-mcp",
      "args": ["--config", "/Users/<you>/.config/frixmcp/config.toml"]
    }
  }
}
```

On Windows, set `command` to the full path to `frix-mcp.exe` and replace the `--config` path with your file location. In JSON, escape each backslash (for example, `C:\\Users\\<you>\\.cargo\\bin\\frix-mcp.exe`).

On startup the server prints the router account and its rights on stderr. In Claude Code, `/mcp` should show `frix` as connected with 15 tools.

## Tools

| Tool | What it returns |
|------|-----------------|
| `get_system_info` | model, firmware, uptime, router account and its rights |
| `get_wan_status` | connection type and state, public IP, DNS servers |
| `get_bandwidth` | current traffic and the last 20 samples, line maximums, byte counters |
| `get_dsl_status` | DSL line sync, SNR, attenuation, errors (empty on non-DSL connections) |
| `list_hosts` | devices known to the router, optionally only active ones, with mesh info |
| `get_host` | one device by MAC address |
| `get_mesh_topology` | mesh nodes and links with band and speed |
| `get_wifi_status` | each Wi-Fi network (2.4 GHz, 5 GHz, guest): SSID, band, channel, state, clients |
| `list_wifi_clients` | clients of each Wi-Fi network with signal, speed and channel width |
| `get_lan_config` | LAN addressing and DHCP server |
| `get_device_log` | the router's event log, paged |
| `get_time_and_update` | time, NTP servers, firmware update state |
| `list_port_forwardings` | port forwarding rules |
| `get_access_control` | parental control profiles, or the profile of one device |
| `list_smarthome_devices` | Smart Home devices (read-only) |

## Security model

The guarantees hold only if the AI has no shell on your computer. A model that can run commands can read the password from the keyring and talk to the router directly, bypassing this server. Use Claude Desktop, or Claude Code with Bash denied, for example with this `.claude/settings.json` next to `.mcp.json`:

```json
{
  "enabledMcpjsonServers": ["frix"],
  "permissions": { "deny": ["Bash", "Read", "Edit", "Write", "WebFetch", "WebSearch"] }
}
```

Everything the router returns (device names, SSIDs, log lines) is passed to the model as untrusted data, with a fixed header that says so. See `SECURITY.md`.

## Not included

- Write operations (renaming devices, blocking internet access, turning the guest Wi-Fi on or off) are designed in `docs/PROJECT.md` §8.2 but not implemented.
- Smart Home write tools will not be built: there is no device to test them on (#16).
- The `frix-web` dashboard crate is an empty placeholder.

## Development

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features      # no router or network needed
cargo deny check
```

The tests run against recorded router responses with personal data removed (`crates/frix-core/tests/fixtures/`). To record your own, see `cargo xtask record`. The design document, glossary and decision records are in `docs/PROJECT.md`, `GLOSSARY.md` and `docs/adr/`.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.

FRITZ!Box and FRITZ!OS are trademarks of AVM / FRITZ! GmbH. This project is not affiliated with them.
