import unittest

from streamline_bridge.http.download_tickets import MAX_TICKETS, TICKET_SECONDS, DownloadTickets


class DownloadTicketTests(unittest.TestCase):
    def setUp(self) -> None:
        self.now = 0.0
        self.tickets = DownloadTickets(lambda: self.now)

    def test_a_ticket_opens_its_recording_once(self) -> None:
        ticket = self.tickets.issue("side-a")

        self.assertTrue(self.tickets.redeem(ticket, "side-a"))
        self.assertFalse(self.tickets.redeem(ticket, "side-a"))

    def test_a_ticket_tried_on_another_recording_is_used_up(self) -> None:
        ticket = self.tickets.issue("side-a")

        self.assertFalse(self.tickets.redeem(ticket, "side-b"))
        self.assertFalse(self.tickets.redeem(ticket, "side-a"))

    def test_a_ticket_expires(self) -> None:
        ticket = self.tickets.issue("side-a")
        self.now += TICKET_SECONDS

        self.assertFalse(self.tickets.redeem(ticket, "side-a"))

    def test_new_tickets_displace_the_oldest(self) -> None:
        issued = [self.tickets.issue("side-a") for _ in range(MAX_TICKETS + 1)]

        self.assertFalse(self.tickets.redeem(issued[0], "side-a"))
        self.assertTrue(self.tickets.redeem(issued[1], "side-a"))
        self.assertTrue(self.tickets.redeem(issued[-1], "side-a"))


if __name__ == "__main__":
    unittest.main()
