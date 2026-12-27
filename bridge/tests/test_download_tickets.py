from typing import TYPE_CHECKING

import pytest

from streamline_bridge.http.download_tickets import MAX_TICKETS, TICKET_SECONDS, DownloadTickets

if TYPE_CHECKING:
    from clocks import FakeTime


@pytest.fixture
def tickets(clock: FakeTime) -> DownloadTickets:
    return DownloadTickets(clock)


def test_a_ticket_opens_its_recording_once(tickets: DownloadTickets) -> None:
    ticket = tickets.issue("side-a")

    assert tickets.redeem(ticket, "side-a")
    assert not tickets.redeem(ticket, "side-a")


def test_a_ticket_tried_on_another_recording_is_used_up(tickets: DownloadTickets) -> None:
    ticket = tickets.issue("side-a")

    assert not tickets.redeem(ticket, "side-b")
    assert not tickets.redeem(ticket, "side-a")


def test_a_ticket_expires(tickets: DownloadTickets, clock: FakeTime) -> None:
    ticket = tickets.issue("side-a")
    clock.advance(TICKET_SECONDS)

    assert not tickets.redeem(ticket, "side-a")


def test_new_tickets_displace_the_oldest(tickets: DownloadTickets) -> None:
    issued = [tickets.issue("side-a") for _ in range(MAX_TICKETS + 1)]

    assert not tickets.redeem(issued[0], "side-a")
    assert tickets.redeem(issued[1], "side-a")
    assert tickets.redeem(issued[-1], "side-a")
