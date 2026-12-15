#!/usr/bin/env python3
"""Checks the licence audit counts only what is really compiled into the app.

Run: python3 scripts/test_license_audit.py
"""
import pathlib
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import license_audit as la  # noqa: E402

BUILD_ONLY = {"dom_query", "cssparser", "selectors", "dtoa-short", "cssparser-macros"}


def names(s):
    return {x.split("@")[0] for x in s}


class ShippedSet(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.win = la.shipped_closure("x86_64-pc-windows-msvc")
        cls.merged = la.merged_closure("x86_64-pc-windows-msvc")

    def test_old_method_wrongly_includes_compile_time_html_crates(self):
        self.assertTrue(BUILD_ONLY - {"cssparser-macros"} <= names(self.merged), "the feature-merging bug this test guards")

    def test_compile_time_html_crates_do_not_ship(self):
        self.assertFalse(BUILD_ONLY & names(self.win), BUILD_ONLY & names(self.win))

    def test_real_app_crates_ship(self):
        for n in ("tauri", "tauri-utils", "claxon", "nanomp3", "lewton", "ebur128", "cpal"):
            self.assertIn(n, names(self.win))

    def test_no_proc_macro_ships(self):
        for n in ("serde_derive", "tauri-macros", "thiserror-impl"):
            self.assertNotIn(n, names(self.win))

    def test_shipped_is_a_subset_of_the_merged_view(self):
        self.assertLessEqual(names(self.win), names(self.merged))


if __name__ == "__main__":
    unittest.main()
