"""A minimal MCP client for nervess-studio's Streamable HTTP endpoint (stdlib only).

    from mcp_client import Studio
    studio = Studio("http://127.0.0.1:7340/mcp", name="my-agent")
    studio.call("describe_project")

One JSON-RPC request per POST; the `mcp-session-id` header from `initialize` is sent back on
every later request, so the action log records the edits under `name`.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.request
from typing import Any

DEFAULT_URL = os.environ.get("NERVESS_STUDIO_MCP", "http://127.0.0.1:7340/mcp")
PROTOCOL_VERSION = "2025-06-18"


class ToolError(RuntimeError):
    """A tool answered `isError: true`; the message says what to fix."""

    def __init__(self, tool: str, message: str):
        super().__init__(f"{tool}: {message}")
        self.tool = tool
        self.message = message


class Studio:
    def __init__(self, url: str = DEFAULT_URL, name: str = "example-agent", timeout: float = 300):
        self.url = url
        self.timeout = timeout
        self.session_id: str | None = None
        self._id = 0
        init = self.request(
            "initialize",
            {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": name, "version": "1.0"},
            },
        )
        self.instructions: str = init.get("instructions", "")
        self.notify("notifications/initialized")

    def _post(self, message: dict) -> dict | None:
        headers = {"content-type": "application/json", "accept": "application/json"}
        if self.session_id:
            headers["mcp-session-id"] = self.session_id
        req = urllib.request.Request(
            self.url, data=json.dumps(message).encode(), headers=headers, method="POST"
        )
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                sid = resp.headers.get("mcp-session-id")
                if sid:
                    self.session_id = sid
                body = resp.read()
        except urllib.error.URLError as e:
            raise ConnectionError(
                f"cannot reach nervess-studio at {self.url} ({e}); start it with `nervess-studio`"
            ) from e
        return json.loads(body) if body else None

    def request(self, method: str, params: dict | None = None) -> Any:
        self._id += 1
        reply = self._post({"jsonrpc": "2.0", "id": self._id, "method": method, "params": params or {}})
        if reply is None:
            raise RuntimeError(f"{method}: no reply")
        if "error" in reply:
            raise RuntimeError(f"{method}: {reply['error'].get('message', reply['error'])}")
        return reply["result"]

    def notify(self, method: str, params: dict | None = None) -> None:
        self._post({"jsonrpc": "2.0", "method": method, "params": params or {}})

    def call(self, tool: str, args: dict | None = None) -> Any:
        """Call a tool; returns its structured result, raises ToolError if it failed."""
        result = self.request("tools/call", {"name": tool, "arguments": args or {}})
        if result.get("isError"):
            text = " ".join(c.get("text", "") for c in result.get("content", []))
            raise ToolError(tool, text)
        if "structuredContent" in result:
            return result["structuredContent"]
        text = "".join(c.get("text", "") for c in result.get("content", []))
        try:
            return json.loads(text)
        except ValueError:
            return text

    def tools(self) -> list[str]:
        return [t["name"] for t in self.request("tools/list")["tools"]]

    def resource(self, uri: str) -> str:
        return self.request("resources/read", {"uri": uri})["contents"][0]["text"]

    def prompt(self, name: str, **arguments: str) -> str:
        got = self.request("prompts/get", {"name": name, "arguments": arguments})
        return got["messages"][0]["content"]["text"]
