import asyncio

from streamline_bridge.fanout import ClientFanout


async def test_a_client_reads_queued_chunks_as_one_write() -> None:
    fanout = ClientFanout(2)
    with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
        fanout.publish(b"left")
        fanout.publish(b"right")
        await asyncio.sleep(0)

        assert await anext(stream.batches()) == b"leftright"

        assert fanout.snapshot().clients == 1
    assert fanout.snapshot().clients == 0


async def test_overflow_evicts_a_slow_client() -> None:
    fanout = ClientFanout(1)
    with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
        for chunk in (b"first", b"second", b"after eviction"):
            fanout.publish(chunk)

        assert [batch async for batch in stream.batches()] == []

        snapshot = fanout.snapshot()
        assert snapshot.clients == 0
        assert snapshot.slow_clients == 1


async def test_close_ends_streams_without_counting_slow_clients() -> None:
    fanout = ClientFanout(2)
    with fanout.connect("192.0.2.10", "/streamline.wav") as stream:
        fanout.close()

        assert [batch async for batch in stream.batches()] == []

        snapshot = fanout.snapshot()
        assert snapshot.clients == 0
        assert snapshot.slow_clients == 0
