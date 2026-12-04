import unittest

from sequence_slots import analyze_sequence_slots


class SequenceSlotTests(unittest.TestCase):
    def setUp(self):
        self.capture_info = {
            "displays": [{"mode_refresh_hz": 120.0}],
            "capture_cap_hz": 240,
            "point_pixel_scale_valid": True,
            "point_pixel_scale": 2,
            "output_scale": 2,
            "configured_pixels": [2400, 1520],
        }
        self.source = [{"number": i, "id": i % 1024, "started": 100 + i / 120}
                       for i in range(241)]
        self.events = [
            {"time": 100 + i / 120, "status": "complete", "clock": "display",
             "source_number": i, "width": 2400, "height": 1520}
            for i in range(240)
        ]

    def diagnose(self):
        return analyze_sequence_slots(self.events, self.source, self.capture_info, 100, 102)

    def test_complete_120_hz_sequence_passes(self):
        result = self.diagnose()
        self.assertTrue(result["passed"])
        self.assertEqual(result["status"], "passed")
        self.assertAlmostEqual(result["measured_refresh_hz"], 120.0, places=5)
        self.assertEqual(result["complete_120_slot_windows"], 121)
        self.assertEqual(result["verified_120_slot_windows"], 121)
        self.assertEqual(result["unobserved_slots"], 0)

    def test_integer_second_edge_does_not_invent_a_missing_refresh(self):
        period = 1 / 119.9998
        self.events = [
            {"time": 100 + i * period - 0.000001, "status": "complete",
             "clock": "display", "source_number": i, "width": 2400, "height": 1520}
            for i in range(1, 240)
        ]
        self.assertEqual(sum(100 <= event["time"] < 101 for event in self.events), 119)
        result = self.diagnose()
        self.assertTrue(result["passed"])
        self.assertEqual(result["complete_slots"], 239)
        self.assertEqual(result["source_missing_numbers"], 0)

    def test_adjacent_repeated_and_skipped_emitted_code_fails(self):
        self.events[20]["source_number"] = 19
        result = self.diagnose()
        self.assertFalse(result["passed"])
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["adjacent_slot_repeats"], 1)
        self.assertEqual(result["adjacent_slot_emitted_unobserved"], 1)
        self.assertLess(result["verified_120_slot_windows"], result["complete_120_slot_windows"])

    def test_generator_gap_is_reported_as_source_insufficient(self):
        self.source.pop(20)
        for i in range(20, 240):
            self.events[i]["source_number"] = i + 1
        result = self.diagnose()
        self.assertFalse(result["passed"])
        self.assertEqual(result["status"], "source_insufficient")
        self.assertEqual(result["source_missing_numbers"], 1)
        self.assertEqual(result["source_missing_numbers_in_trial"], 1)
        self.assertEqual(result["adjacent_slot_source_gaps"], 1)
        self.assertEqual(result["adjacent_slot_emitted_unobserved"], 0)

    def test_missing_capture_does_not_blame_renderer(self):
        del self.events[20]
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["unobserved_slots"], 1)
        self.assertEqual(result["emitted_during_capture_gaps"], 1)
        self.assertEqual(result["adjacent_slot_emitted_unobserved"], 0)

    def test_idle_slot_cannot_pass(self):
        self.events[20]["status"] = "idle"
        result = self.diagnose()
        self.assertEqual(result["status"], "failed")
        self.assertEqual(result["idle_slots"], 1)

    def test_ambiguous_phase_change_cannot_pass(self):
        for event in self.events[20:100]:
            event["time"] += 1 / 240
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["phase_discontinuities"], 2)

    def test_duplicate_callback_cannot_pass(self):
        duplicate = dict(self.events[20])
        duplicate["time"] += 0.0001
        self.events.insert(21, duplicate)
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["duplicate_callback_slots"], 1)

    def test_non_120_hz_display_is_inconclusive(self):
        self.capture_info["displays"][0]["mode_refresh_hz"] = 60.0
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["reason"], "120_hz_display_mode_not_reported")

    def test_missing_trial_boundaries_cannot_pass(self):
        result = analyze_sequence_slots(self.events, self.source, self.capture_info)
        self.assertEqual(result["status"], "inconclusive")

    def test_missing_edge_samples_cannot_pass(self):
        self.events = self.events[20:-20]
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["unobserved_leading_slots"], 20)
        self.assertEqual(result["unobserved_trailing_slots"], 20)

    def test_wrong_capture_size_cannot_pass(self):
        self.events[20]["width"] = 1200
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["size_mismatched_samples"], 1)

    def test_missing_capture_size_cannot_pass(self):
        del self.capture_info["configured_pixels"]
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["reason"], "native_120_hz_capture_not_configured")

    def test_missing_capture_cap_cannot_pass(self):
        self.capture_info["capture_cap_hz"] = None
        result = self.diagnose()
        self.assertEqual(result["status"], "inconclusive")
        self.assertEqual(result["reason"], "native_120_hz_capture_not_configured")


if __name__ == "__main__":
    unittest.main()
