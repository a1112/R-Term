import contextlib
import io
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

import run
import session
import sequence


class SummaryTests(unittest.TestCase):
    def test_lost_pty_fails_without_waiting_for_the_full_capture_timeout(self):
        with tempfile.TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            (scratch / "session.lock").write_text("123")
            with mock.patch.object(run.os, "kill", side_effect=ProcessLookupError):
                with self.assertRaisesRegex(RuntimeError, "benchmark PTY exited"):
                    run.wait_for_trials(scratch, scratch, 1, 8, 1, (), ["raycaster"])

    def make_run(self, output, hz=120, *, pixels=(2400, 1520), configured=(2400, 1520)):
        row = {"round": 1, "game": "lantern-delta", "start": 100.0, "stop": 102.0,
               "seconds": 2.0, "bytes": 20000, "source_frames": 2 * hz,
               "rterm_cpu_pct": 10.0, "game_cpu_pct": 2.0}
        (output / "trials.jsonl").write_text(json.dumps(row) + "\n")
        (output / "window.json").write_text(json.dumps({"width": 1200, "height": 760, "cols": 116, "rows": 31}))
        (output / "capture-info.json").write_text(json.dumps({
            "configured_pixels": configured, "point_pixel_scale_valid": True,
            "point_pixel_scale": 2, "output_scale": 2, "capture_scale_mode": "native",
            "capture_cap_hz": 120,
            "displays": [{"mode_refresh_hz": 120.0}],
        }))
        (output / "frames.csv").write_text("".join(
            f"{100 + i / hz:.9f},1,complete,{pixels[0]},{pixels[1]},20.0,display,100.0\n"
            for i in range(2 * hz)
        ))
        return {"workloads": ["lantern-delta"], "rounds": 1, "seconds": 2,
                "macos": "test", "cpu": "test", "capture_cap_hz": 120,
                "require_120fps": True, "max_visible_p95_ms": 15, "lantern_fps": 120}

    def summarize(self, output, metadata):
        with contextlib.redirect_stdout(io.StringIO()):
            passed = run.summarize(output, metadata)
        return passed, json.loads((output / "report.json").read_text())

    def test_strict_120fps_requires_every_second_and_round(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output)
            passed, report = self.summarize(output, metadata)
            self.assertTrue(passed)
            self.assertTrue(report["strict_120fps_passed"]["lantern-delta"])
            self.assertEqual(report["trials"][0]["visible_per_second"], [120, 120])
            self.assertAlmostEqual(report["summary"]["lantern-delta"]["p95_gap_ms"], 1000 / 120, places=4)
            self.assertTrue(report["visible_p95_passed"]["lantern-delta"])
            self.assertEqual(report["summary"]["lantern-delta"]["callback_delay_p95_us"], 100.0)

    def test_foreground_gate_detects_switch_away_and_back_between_samples(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output)
            metadata["require_foreground"] = True
            path = output / "foreground.json"
            for brief_switch, expected in ((False, "continuous"), (True, "interrupted")):
                timeline = [{"time": 99.5, "target_active": True}]
                if brief_switch:
                    timeline.extend([{"time": 100.75, "target_active": False},
                                     {"time": 100.77, "target_active": True}])
                timeline.append({"time": 102.5, "target_active": True})
                path.write_text(json.dumps(timeline))
                passed, report = self.summarize(output, metadata)
                self.assertEqual(report["trials"][0]["foreground"], expected)
                self.assertEqual(passed, not brief_switch)
                self.assertEqual(report["passed"], passed)
                self.assertTrue(report["strict_120fps_passed"]["lantern-delta"])

    def test_foreground_gate_requires_timeline_on_both_ends_of_trial(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output)
            metadata["require_foreground"] = True
            for times in ([], [100.1, 102.5], [99.5, 101.9]):
                (output / "foreground.json").write_text(json.dumps([
                    {"time": t, "target_active": True} for t in times
                ]))
                passed, report = self.summarize(output, metadata)
                self.assertFalse(passed)
                self.assertEqual(report["trials"][0]["foreground"], "unverified")

    def test_15ms_gate_can_pass_while_strict_120_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output, hz=100)
            passed, report = self.summarize(output, metadata)
            self.assertFalse(passed)
            self.assertTrue(report["visible_p95_passed"]["lantern-delta"])
            self.assertFalse(report["strict_120fps_checks"]["lantern-delta"]["visible_updates_each_second"])
            self.assertFalse(report["strict_120fps_passed"]["lantern-delta"])

    def test_idle_duplicate_and_wrong_size_do_not_create_updates(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output, pixels=(1200, 760))
            lines = (output / "frames.csv").read_text().splitlines()
            lines[1] = lines[1].replace(",1,complete,", ",0,complete,")
            lines.insert(2, "100.012,0,idle,0,0,0,display,100.0")
            (output / "frames.csv").write_text("\n".join(lines) + "\n")
            passed, report = self.summarize(output, metadata)
            stats = report["summary"]["lantern-delta"]
            self.assertFalse(passed)
            self.assertEqual(stats["duplicate_samples"], 1)
            self.assertEqual(stats["status_counts"]["idle"], 1)
            self.assertFalse(report["strict_120fps_checks"]["lantern-delta"]["capture_integrity"])
            self.assertFalse(report["strict_120fps_checks"]["lantern-delta"]["visible_updates_each_second"])

    def test_sparse_or_missing_frames_fail_without_fabricated_p95(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output)
            (output / "frames.csv").write_text("100.5,0,idle,0,0,0,display\n")
            passed, report = self.summarize(output, metadata)
            self.assertFalse(passed)
            self.assertIsNone(report["summary"]["lantern-delta"]["p95_gap_ms"])
            self.assertEqual(report["trials"][0]["visible_per_second"], [0, 0])
            self.assertFalse(report["visible_p95_passed"]["lantern-delta"])

    def test_logical_scale_is_labeled_and_cannot_certify_native_pixels(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_run(output, pixels=(1200, 760), configured=(1200, 760))
            info_path = output / "capture-info.json"
            info = json.loads(info_path.read_text())
            info.update(capture_scale_mode="logical", output_scale=1)
            info_path.write_text(json.dumps(info))
            passed, report = self.summarize(output, metadata)
            self.assertFalse(passed)
            self.assertTrue(report["strict_120fps_checks"]["lantern-delta"]["capture_integrity"])
            self.assertFalse(report["strict_120fps_checks"]["lantern-delta"]["capture_configuration"])
            self.assertEqual(report["capture_info"]["capture_scale_mode"], "logical")

    def make_sequence_run(self, output):
        metadata = self.make_run(output)
        metadata.update(workloads=["sequence"], suite="sequence")
        row = json.loads((output / "trials.jsonl").read_text())
        row.update(game="sequence", source_timing_frames=240,
                   source_timing_file="sequence-source-1.jsonl")
        (output / "trials.jsonl").write_text(json.dumps(row) + "\n")
        source = [{"id": i, "number": i, "started": 100 + i / 120,
                   "finished": 100 + i / 120 + 0.0002} for i in range(240)]
        (output / "sequence-source-1.jsonl").write_text(
            "".join(json.dumps(event) + "\n" for event in source))
        (output / "frames.csv").write_text("".join(
            f"{100 + i / 120 + 0.001:.9f},1,complete,2400,1520,20,display,100,{i}\n"
            for i in range(240)))
        return metadata

    def test_sequence_gate_uses_decoded_ids_and_source_timing(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            passed, report = self.summarize(output, self.make_sequence_run(output))
            row = report["trials"][0]
            self.assertTrue(passed)
            self.assertEqual((row["sequence_first"], row["sequence_last"]), (0, 239))
            self.assertEqual(row["sequence_missing"], 0)
            self.assertTrue(row["sequence_slots"]["passed"])
            self.assertAlmostEqual(row["sequence_visible_latency_p95_ms"], 1.0, places=4)

    def test_sequence_gate_rejects_missing_or_invalid_codes(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_sequence_run(output)
            lines = (output / "frames.csv").read_text().splitlines()
            lines[20] = lines[20].rsplit(",", 1)[0] + ",21"
            lines[30] = lines[30].rsplit(",", 1)[0] + ",-1"
            (output / "frames.csv").write_text("\n".join(lines) + "\n")
            passed, report = self.summarize(output, metadata)
            self.assertFalse(passed)
            row = report["trials"][0]
            self.assertEqual(row["sequence_missing"], 2)
            self.assertEqual(row["sequence_invalid_codes"], 1)
            self.assertFalse(report["strict_120fps_checks"]["sequence"]["sequence_integrity"])

    def test_slot_pass_does_not_override_original_exact_second_gate(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = self.make_sequence_run(output)
            period = 1 / 119.9998
            source = [{"id": i, "number": i, "started": 100 + i * period - 0.001001,
                       "finished": 100 + i * period - 0.000801} for i in range(240)]
            (output / "sequence-source-1.jsonl").write_text(
                "".join(json.dumps(event) + "\n" for event in source))
            (output / "frames.csv").write_text("".join(
                f"{100 + i * period - 0.000001:.9f},1,complete,2400,1520,20,display,100,{i}\n"
                for i in range(1, 240)))
            passed, report = self.summarize(output, metadata)
            self.assertFalse(passed)
            self.assertFalse(report["strict_120fps_passed"]["sequence"])
            self.assertEqual(report["trials"][0]["visible_per_second"][0], 119)
            self.assertTrue(report["trials"][0]["sequence_slots"]["passed"])

    def test_saved_sequence_replay_is_read_only_and_keeps_gates(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            metadata = dict(self.make_sequence_run(output), require_foreground=True)
            (output / "foreground.json").write_text(json.dumps([
                {"time": 99.5, "target_active": True}, {"time": 102.5, "target_active": True}
            ]))
            passed, original = self.summarize(output, metadata)
            self.assertTrue(passed)
            before = {path.name: path.read_bytes() for path in output.iterdir()}
            script = Path(run.__file__).with_name("sequence_slots.py")
            result = subprocess.run([sys.executable, str(script), str(output)], check=True,
                                    capture_output=True, text=True)
            replay = json.loads(result.stdout)
            self.assertEqual(replay["original_strict_120fps_passed"], original["strict_120fps_passed"])
            self.assertEqual(replay["replayed_strict_120fps_passed"], original["strict_120fps_passed"])
            self.assertTrue(replay["replayed_foreground_continuous"])
            self.assertTrue(replay["rounds"][0]["passed"])
            self.assertEqual(before, {path.name: path.read_bytes() for path in output.iterdir()})

    def test_native_bundle_needs_no_web_assets(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "R-Term.app"
            info = app / "Contents/Info.plist"
            info.parent.mkdir(parents=True)
            info.write_bytes(plistlib.dumps({"CFBundleExecutable": "rterm"}))
            self.assertEqual(run.app_kind(app), "native")
            self.assertIsNone(run.web_assets_digest(app))


class SequenceFrameTests(unittest.TestCase):
    def test_frame_encodes_number_in_complementary_bands(self):
        for number in [0, 1, 255, 511, 1023, 1024]:
            frame = sequence.frame(number, 24, 80)
            self.assertTrue(frame.startswith(b"\x1b[?2026h"))
            self.assertTrue(frame.endswith(b"\x1b[0m\x1b[?2026l"))
            first_row = frame.split(b"\x1b[2;1H", 1)[0]
            codes = re.findall(rb"\x1b\[48;2;(16|240);\1;\1m", first_row)
            self.assertEqual(len(codes), 20)
            value = 0
            for bit in range(10):
                first, second = codes[bit * 2:bit * 2 + 2]
                self.assertNotEqual(first, second)
                value |= (first == b"240") << bit
            self.assertEqual(value, number % sequence.MODULUS)


class ProcessSamplingTests(unittest.TestCase):
    def test_process_query_keeps_forwarding_a_full_pty_buffer(self):
        reader, writer = os.pipe()
        data = b"x" * (512 * 1024)
        written = threading.Event()
        forwarded = []

        def write_source():
            remaining = memoryview(data)
            while remaining:
                remaining = remaining[os.write(writer, remaining):]
            written.set()

        producer = threading.Thread(target=write_source, daemon=True)
        producer.start()
        try:
            def query():
                if not written.wait(3):
                    raise RuntimeError("source was blocked during process sampling")
                return {"result": 42}

            with mock.patch.object(session, "write_all",
                                   side_effect=lambda _fd, part: forwarded.append(bytes(part))):
                result = session.query_while_forwarding(reader, query)
            self.assertEqual(result, {"result": 42})
            self.assertGreater(sum(map(len, forwarded)), 256 * 1024)
        finally:
            producer.join(timeout=3)
            os.close(reader)
            os.close(writer)

    def test_process_query_propagates_errors(self):
        with self.assertRaisesRegex(ValueError, "query failed"):
            def fail():
                raise ValueError("query failed")

            session.query_while_forwarding(0, fail)


class RafProbeTests(unittest.TestCase):
    def test_request_is_inserted_only_after_complete_split_frame(self):
        probe = session.RafProbe(123, 2)
        sent = []
        with mock.patch.object(session, "write_all", side_effect=lambda _fd, data: sent.append(bytes(data))):
            probe.write(b"frame\x1b[?20")
            probe.write(b"26ltail")
        self.assertEqual(b"".join(sent), b"frame\x1b[?2026l\x1b]9999;rterm-raf;123;2\x07tail")

    def test_fragmented_long_response_keeps_all_intervals(self):
        probe = session.RafProbe(123)
        packet = b"\x1b]9999;rterm-raf;123;" + b",".join([b"8333"] * 240) + b"\x07"
        fragments = [packet[offset:offset + 37] for offset in range(0, len(packet), 37)]
        with mock.patch.object(session.os, "read", side_effect=fragments):
            for _ in fragments:
                probe.receive()
        self.assertEqual(probe.intervals_us, [8333] * 240)

    def test_truncated_response_is_not_accepted(self):
        probe = session.RafProbe(123, 3)
        with mock.patch.object(session.os, "read", return_value=b"\x1b]9999;rterm-raf;123;8333,8333\x07"):
            with self.assertRaisesRegex(RuntimeError, "invalid or incomplete"):
                probe.receive()


if __name__ == "__main__":
    unittest.main()
