import unittest

from resident_summary import summarize


def samples(run=1, total=100, times=(16, 27, 39, 53, 66)):
    return [dict(Build="lite", Run=str(run), FromFrameSec=str(at), Home="False", Small="False",
                 KeepHeap="False", BuildRunning="False", Missing="0", HistoryFrame="True",
                 Processes="5", Dedicated=str(total), Commit="200", Cli="27", Gui="65",
                 ReadyMs="2200") for at in times]


class Resident(unittest.TestCase):
    def test_median_of_launch_medians(self):
        rows = samples(1, 95, range(15, 76)) + samples(2, 105) + samples(3, 101)
        result = summarize(rows, 3)["lite"]
        self.assertEqual(result["median"]["Dedicated"], 101)
        self.assertEqual(result["median"]["Others"], 9)
        self.assertEqual(result["excess_mib"], 48)

    def test_exclusions_and_coverage(self):
        rows = samples(times=(14, 16, 27, 39, 43, 48, 53, 66, 76))
        rows[4]["BuildRunning"] = "True"
        rows[5]["Missing"] = "1"
        result = summarize(rows, 1)["lite"]["runs"][0]
        self.assertEqual((result["n"], result["excluded"]), (5, 4))
        for incomplete in (rows[:7], samples()*2, samples(times=range(40, 71))):
            with self.assertRaises(ValueError):
                summarize(incomplete, 1)

    def test_no_measurement_from_proxy_or_invalid_sample(self):
        for key, value in (("ReadyMs", "33"), ("Small", "True"), ("Home", "True"),
                           ("KeepHeap", "True"), ("Dedicated", "1"), ("Cli", "0"),
                           ("Commit", "nan"), ("HistoryFrame", "False"), ("Gui", "inf")):
            rows = samples()
            rows[0][key] = value
            with self.assertRaises(ValueError):
                summarize(rows, 1, legacy_frame=True)
        rows = samples()
        for row in rows:
            del row["HistoryFrame"]
        with self.assertRaises(ValueError):
            summarize(rows, 1)
        self.assertEqual(summarize(rows, 1, legacy_frame=True)["lite"]["median"]["Cli"], 27)
        with self.assertRaises(ValueError):
            summarize(samples(), 5)
