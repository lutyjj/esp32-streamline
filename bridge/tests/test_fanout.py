from __future__ import annotations

import asyncio
import unittest

from streamline_bridge.fanout import ClientFanout


class ClientFanoutTests(unittest.IsolatedAsyncioTestCase):
    async def test_a_client_reads_queued_chunks_as_one_write(self) -> None:
        fanout = ClientFanout(2)
        with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
            fanout.publish(b"left")
            fanout.publish(b"right")
            await asyncio.sleep(0)

            self.assertEqual(await anext(stream.batches()), b"leftright")

            self.assertEqual(fanout.snapshot()["clients"], 1)
        self.assertEqual(fanout.snapshot()["clients"], 0)

    async def test_overflow_evicts_a_slow_client(self) -> None:
        fanout = ClientFanout(1)
        with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
            for chunk in (b"first", b"second", b"after eviction"):
                fanout.publish(chunk)

            self.assertEqual([batch async for batch in stream.batches()], [])

            snapshot = fanout.snapshot()
            self.assertEqual(snapshot["clients"], 0)
            self.assertEqual(snapshot["slow_clients"], 1)

    async def test_close_ends_streams_without_counting_slow_clients(self) -> None:
        fanout = ClientFanout(2)
        with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
            fanout.close()

            self.assertEqual([batch async for batch in stream.batches()], [])

            snapshot = fanout.snapshot()
            self.assertEqual(snapshot["clients"], 0)
            self.assertEqual(snapshot["slow_clients"], 0)


if __name__ == "__main__":
    unittest.main()
