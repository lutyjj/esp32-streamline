"""The page of the bridge console."""

import secrets
from importlib.resources import files

from fastapi import APIRouter
from fastapi.responses import HTMLResponse

router = APIRouter()

PAGE = files("streamline_bridge").joinpath("console.html")


@router.get("/", include_in_schema=False)
def get_console() -> HTMLResponse:
    # The console requests everything relative to itself, so a path prefix in front works.
    nonce = secrets.token_urlsafe(18)
    body = PAGE.read_bytes().replace(b"<script", f'<script nonce="{nonce}"'.encode())
    body = body.replace(b"<style", f'<style nonce="{nonce}"'.encode())
    return HTMLResponse(
        body,
        headers={
            "Cache-Control": "no-store",
            "X-Content-Type-Options": "nosniff",
            "Referrer-Policy": "no-referrer",
            "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
            "Content-Security-Policy": (
                f"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; "
                "font-src data:; img-src data:; connect-src 'self'; form-action 'self'; "
                "base-uri 'none'; frame-ancestors 'self'"
            ),
        },
    )
