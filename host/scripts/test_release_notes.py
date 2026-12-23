from datetime import date
import unittest

from release_notes import render


def manifest(*arches):
    return {
        "version": "0.32.24", "tag": "rust-v0.32.24", "architectures": list(arches),
        "files": [{"name": f"eaclip-0.32.24-windows-{arch}{suffix}"}
                  for arch in arches for suffix in (".zip", "-setup.exe", "-cli.zip", ".SHA256SUMS.txt")],
    }


class ReleaseNotesTests(unittest.TestCase):
    changes = "### 改进\n\n- 按用途查找设置。"
    notes = "# ClipHost 0.32.24\n\n" + changes
    published = date(2026, 12, 23)

    def test_only_selected_architectures_and_user_downloads(self):
        for arches in (["x64"], ["arm64"], ["arm64", "x64"]):
            with self.subTest(arches=arches):
                page = render(manifest(*arches), self.notes, self.published)
                table, changes = page.split("\n\n", 1)
                self.assertTrue(table.startswith("<table>"))
                self.assertEqual(table.count("<a "), 2 * len(arches))
                self.assertLess(table.index("安装版"), table.index("便携版"))
                self.assertNotIn("cli.zip", table)
                self.assertNotIn("SHA256", table)
                self.assertTrue(table.endswith("<p>(2026-12-23)</p>"))
                self.assertEqual(changes, self.changes + "\n")
                for arch, label in (("x64", "Windows x64"), ("arm64", "Windows ARM64")):
                    self.assertEqual(label in table, arch in arches)
                    for suffix in ("-setup.exe", ".zip"):
                        name = f"eaclip-0.32.24-windows-{arch}{suffix}"
                        url = "https://github.com/ceastld/eaclip/releases/download/rust-v0.32.24/" + name
                        self.assertEqual(f'href="{url}">{name}</a>' in table, arch in arches)
                if len(arches) == 2:
                    self.assertLess(table.index("Windows x64"), table.index("Windows ARM64"))

    def test_no_partial_or_mismatched_table(self):
        data = manifest("x64")
        for bad in (manifest(), manifest("x64", "x64"), manifest("other"),
                    dict(data, tag="rust-v0.32.23"), dict(data, files=data["files"][1:])):
            with self.assertRaises(ValueError):
                render(bad, self.notes, self.published)
        for notes in ("# ClipHost 0.32.24\n", "# 0.32.240\n- wrong release"):
            with self.assertRaises(ValueError):
                render(data, notes, self.published)
