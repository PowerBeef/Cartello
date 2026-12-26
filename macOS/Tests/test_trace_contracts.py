"""Synthetic event records only. No display, account or cartridge required."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Tools"))
from trace_contracts import (
    Event,
    Trace,
    differences,
    playback,
    scheduling,
    audio_sources,
    color_targets,
)


def feedback():
    # The RGB callbacks deliberately arrive in reverse order.
    lines = ["IMAGE 1 640 240 000000000000001a", "IMAGE 0 640 240 0000000000000000"]
    vi = []
    for f in range(2):
        vi.append(["0", "320", "2", "0", "0", "0000000000000000"])
        for name, payload in (
            ("FIELD", "0 320 2"),
            ("MODE", "2 1 1"),
            ("AREA", "1 2 3"),
            ("SUPPORT", "32768 0 2"),
            ("TAIL", "0 0 0"),
        ):
            lines.append(f"E {name} {f} 7 7 0 0 0 0 0 {payload}")
    return lines, (vi, [], {})


class TraceContracts(unittest.TestCase):
    def test_missing_and_reordered(self):
        lines, raw = feedback()
        for bad in (
            lines[:-1],
            lines + [lines[0]],
            lines + ["E FIELD"],
            lines + ["IMAGE 2 640 240 000000000000001a"],
            lines + ["E ONSET 1 7 7 0 0 0 0 0 0 0 0"],
            lines + ["E PCM 1 7 7 0 0 0 0 0 256 0 1"],
        ):
            with self.assertRaises(ValueError):
                Trace(bad, raw)
        raw[0][0][4] = "1"
        with self.assertRaisesRegex(ValueError, "AI cursor"):
            Trace(lines, raw)

    def test_fingerprint_order_and_coverage(self):
        lines, raw = feedback()
        a = Trace(lines, raw)
        self.assertEqual(
            a.summary, Trace(lines[1:2] + lines[:1] + lines[2:], raw).summary
        )
        self.assertEqual(1, differences(a, a)["IMAGE"]["signal_equal"])
        missing = Trace(lines[1:], raw)
        result = differences(a, missing)
        self.assertEqual((1, 1), (result["IMAGE"]["first"], result["IMAGE"]["common"]))
        self.assertEqual(result["conditional"]["lit"], 0)
        different = Trace([line.replace("001a", "001b") for line in lines], raw)
        self.assertEqual(
            differences(a, different)["conditional"], {"lit": 1, "equal": 0, "first": 1}
        )
        support = Trace([line.replace("32768 0 2", "32768 1 2") for line in lines], raw)
        self.assertEqual(differences(a, support)["conditional"]["lit"], 0)

    def test_fifo_word_addresses(self):
        # Two full blocks with an intervening empty submission. Addresses
        # 0x1c00..0x1ffc and 0x6000..0x63fc, four bytes per stereo word.
        ai = [
            Event("AI", 0, 0x1C00, 1024, 0),
            Event("AI", 0, 0x3000, 0, 1),
            Event("AI", 0, 0x4000, 1024, 1),
        ]
        blocks = [
            Event("ADDR", 0, 256, 560503048, 3623727104),
            Event("ADDR", 0, 512, 672903473, 83558400),
        ]
        onset = Event("ONSET", 0, 257, 0x6004, 0)
        result = playback(ai, blocks, 512, onset, 3)
        self.assertEqual(1, result["displaced"])
        self.assertEqual(0, result["address_failures"])
        self.assertTrue(result["onset_address"] and result["bounded"])
        self.assertFalse(playback(ai, blocks, 512, onset, 1)["bounded"])
        wrong = playback(ai, blocks[::-1], 512, Event("ONSET", 0, 257, 0x4004, 0), 3)
        self.assertEqual(2, wrong["address_failures"])
        self.assertFalse(wrong["onset_address"])
        self.assertFalse(playback(ai, blocks, 513, None, 3)["bounded"])

    def test_yield_request_is_not_completion(self):
        def e(kind, x=0, y=0, z=0):
            return Event(kind, 0, x, y, z)

        head = [e("GO", 1, 0, 123), e("SP", 0x400)]
        irq = e("IRQ", 1)
        end = e("BREAK", 4, 1)
        finish = scheduling(head + [end, irq])
        self.assertEqual(1, finish["finished_first"])
        self.assertNotIn("paired", finish)
        yielded = head + [e("BREAK", 2, 1), irq]
        self.assertTrue(scheduling(yielded)["yield_cutoff"])
        resume = e("GO", 1, 1, 123)
        self.assertTrue(scheduling(yielded + [resume])["no_audio_between"])
        audio = [e("GO", 2), end, irq]
        self.assertTrue(
            scheduling(yielded + audio + [e("GO", 1, 1, 456)])["changed_resume_pointer"]
        )
        result = scheduling(
            yielded + audio + [resume, e("SYNC"), end, e("IRQ", 32), irq]
        )
        self.assertEqual(1, result["paired"])
        self.assertEqual(1, result["dp_irq"])
        self.assertEqual(3, result["break_irq"])
        self.assertNotIn("task_cutoff", result)

    def test_yield_requests_after_completion_are_observations_only(self):
        launch = Event("GO", 0, 1, 0, 128)
        done = Event("BREAK", 0, 4, 1, 0)
        ask = Event("SP", 0, 0x400, 0, 0)
        irq = Event("IRQ", 0, 1, 0, 0)
        ack = Event("ACK", 0, 1, 0, 0)
        audio = Event("GO", 0, 2, 0, 256)
        before = scheduling([launch, done, ask])
        self.assertEqual(1, before["late_cutoff"])
        self.assertNotIn("request_after_irq", before)
        events = [launch, done, irq, ack, ask, audio]
        classified = scheduling(events)
        for key in (
            "request_after_completion",
            "request_after_irq",
            "request_after_ack",
            "late_to_audio",
            "request_outside_graphics",
        ):
            self.assertEqual(1, classified[key])
        self.assertNotIn("confirmed", classified)
        self.assertNotIn("requested", classified)
        resumed = scheduling(events + [done, irq, Event("GO", 0, 1, 1, 128)])
        self.assertEqual(1, resumed["unpaired_resume"])
        # A non-SDK stop, an audio task or an earlier ack proves nothing.
        other = scheduling([launch, Event("BREAK", 0, 0, 1, 0), irq, ask, audio, ask])
        self.assertEqual(2, other["request_unclassified"])
        orphan = scheduling([launch, done, ack, irq, ask])
        self.assertNotIn("request_after_ack", orphan)
        self.assertEqual(1, orphan["request_after_irq"])

    def test_audio_snapshots_require_the_producer(self):
        def edge(k, x=0, y=0, z=0):
            return Event(k, 0, x, y, z)

        go = edge("GO", 2)
        cmd = edge("ACMD", 16, 1, 2)
        stop = edge("BREAK", 4)
        output = edge("ASPW", 8, 3, 4)
        queue = edge("AI", 32, 8)
        data = edge("AQUEUE", 8, 4, 5)
        samples = [go, cmd, stop, output, queue, data, edge("AL", 4, 2)]
        self.assertEqual(
            audio_sources(samples), dict(ACMD=1, ASPW=1, AQUEUE=1, reads=1)
        )
        self.assertEqual(audio_sources([go, cmd])["in_flight"], 1)
        self.assertEqual(
            audio_sources([go, edge("ACMD", 0xFFFFFFFF)])["unavailable"], 1
        )
        for bad in (
            [go],
            [cmd],
            [queue, cmd],
            [queue, edge("AQUEUE", 4)],
            [go, cmd, stop],
            [stop, output],
            [go, cmd, stop, edge("ASPW", 4)],
            [edge("AL", 4, 3)],
        ):
            with self.assertRaises(ValueError):
                audio_sources(bad)

    def test_color_image_attribution(self):
        def edge(k, x=0, y=0, z=0, f=0):
            return Event(k, f, x, y, z)

        hdr = edge("TARGETS", 3, 4, 18)
        a = edge("TARGET", 0x100000, 0x10013F, 1)
        b = edge("TARGET", 0x120000, 0x18013F, 2)
        sync = edge("SYNC", 18)
        packet = [hdr, a, b, a, sync]
        irq = edge("IRQ", 32)
        empty = [edge("TARGETS", 0, 0, 2), edge("SYNC", 2)]
        origins = [
            edge("FIELD", 0x100000, 320, 2),
            irq,
            *empty,
            edge("FIELD", 0x100000, 320, 2, 1),
            edge("FIELD", 0x120000, 320, 3, 2),
            edge("FIELD", 0x100280, 320, 2, 3),
            edge("FIELD", 0x120000, 320, 2, 4),
            edge("FIELD", 0x100000, 640, 2, 5),
        ]
        runs, refs, tally = color_targets(packet + origins)
        self.assertEqual(runs[0], (a.payload, b.payload, a.payload))
        self.assertEqual(runs[1], ())
        self.assertEqual(refs, {0: (0, 2, 0), 1: (0, 2, 1), 2: (0, 1, 1)})
        self.assertEqual(
            (tally["one_row"], tally["unattributed"], tally["pending"]), (1, 2, 1)
        )
        self.assertEqual(color_targets([irq])[2]["unpaired_irq"], 1)
        for bad in (
            [a],
            [hdr],
            [sync],
            packet[:-1],
            [hdr, a, a, b, sync],
            [hdr, b, a, b, sync],
            [edge("TARGETS", 3, 4, 8)],
            [hdr, a, b, a, edge("SYNC", 18, f=1)],
            [hdr, a, b, a, edge("SYNC", 16)],
            [hdr, a, edge("TARGET", 1, 1024, 2)],
        ):
            with self.assertRaises(ValueError):
                color_targets(bad)
