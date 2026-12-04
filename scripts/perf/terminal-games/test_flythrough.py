import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import unittest

import flythrough


class FlythroughTests(unittest.TestCase):
    def test_skipped_slots_and_empty_delta_frames_in_the_sample(self):
        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / "source.jsonl"
            records = [
                {"slot": slot, "started": started, "finished": started + .001,
                 "bytes": length, "render_ms": .3, "encode_ms": .2}
                for slot, started, length in ((11, .9, 1200), (12, 1.0, 900), (14, 1.2, 0),
                                             (15, 1.3, 700), (16, 1.4, 500))
            ]
            log.write_text("".join(json.dumps(record) + "\n" for record in records))
            measured = flythrough.source_metrics(log, 1.0, 1.4)
            self.assertEqual(measured["generated_frames"], 3)
            self.assertEqual(measured["encoded_frames"], 2)
            self.assertEqual(measured["skipped_source_slots"], 1)
            self.assertAlmostEqual(measured["write_p95_ms"], 1)
            with self.assertRaisesRegex(RuntimeError, "no flythrough source timing"):
                flythrough.source_metrics(log, 2.0, 3.0)

    def test_both_scenes_are_repeatable_and_have_smaller_delta_output(self):
        compiler = shlex.split(os.environ.get("CC", "cc"))
        if not compiler or not shutil.which(compiler[0]):
            self.skipTest("C compiler unavailable")
        binary = flythrough.build()

        def encode(scene, redraw):
            result = json.loads(subprocess.check_output([binary, "--headless", "--scene", scene,
                                                         "--redraw", redraw, "--frames", "120"]))
            self.assertEqual(result["frames"], 120)
            return result["bytes"], result["checksum"]

        full = {}
        for name in ("station", "circuit"):
            with self.subTest(scene=name):
                full[name] = encode(name, "full")
                delta = encode(name, "delta")
                self.assertEqual(delta, encode(name, "delta"))
                self.assertLess(delta[0], full[name][0])
        self.assertNotEqual(full["station"][1], full["circuit"][1])


if __name__ == "__main__":
    unittest.main()
