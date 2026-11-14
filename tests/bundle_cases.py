"""Package the built plugin and check the bundle and every metadata refusal."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile


SCRIPT, LIBRARY, IID, QT_VERSION, TARGET_OS, VERSION, METADATA = sys.argv[1:8]
# The plugin's catalogs, if any, follow the fixed arguments.
TRANSLATIONS = [Path(path) for path in sys.argv[8:]]
del sys.argv[1:]
LIBRARY = Path(LIBRARY)
CATALOGS = {f"i18n/{path.name}": path for path in sorted(TRANSLATIONS, key=lambda path: path.name)}


class BundleTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)
        self.output = self.root / "plugin.reckless"

    def tearDown(self):
        self.directory.cleanup()

    def package(self, metadata=Path(METADATA), library=LIBRARY, iid=IID,
                qt_version=QT_VERSION, target_os=TARGET_OS, version=VERSION,
                translations=TRANSLATIONS):
        return subprocess.run([
            sys.executable, "-I", SCRIPT, "--metadata", str(metadata), "--version", version,
            "--library", str(library), "--iid", iid, "--qt-version", qt_version,
            "--target-os", target_os, "--output", str(self.output),
            *(f"--translation={path}" for path in translations),
        ], capture_output=True, text=True)

    def catalog(self, name, data=b"key=value\n"):
        directory = self.root / f"catalog-{len(list(self.root.glob('catalog-*')))}"
        directory.mkdir()
        path = directory / name
        path.write_bytes(data)
        return path

    def metadata(self, text):
        path = self.root / f"metadata-{len(list(self.root.glob('metadata-*')))}.json"
        path.write_text(text)
        return path

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        self.assertFalse(self.output.exists())
        self.assertEqual([path.name for path in self.root.glob(".bundle-*")], [])

    def test_bundle(self):
        self.assertEqual(self.package().returncode, 0)
        first = self.output.read_bytes()
        self.assertEqual(self.output.stat().st_mode & 0o777, 0o644)
        with zipfile.ZipFile(self.output) as bundle:
            self.assertEqual(bundle.namelist(),
                             ["manifest.json", f"payload/{LIBRARY.name}", *CATALOGS])
            self.assertEqual(bundle.read(f"payload/{LIBRARY.name}"), LIBRARY.read_bytes())
            for name, path in CATALOGS.items():
                self.assertEqual(bundle.read(name), path.read_bytes())
            manifest = json.loads(bundle.read("manifest.json"))
        source = json.loads(Path(METADATA).read_text())
        compatibility = manifest["entry"].pop("compatibility")
        self.assertEqual(manifest, {
            "format_version": 1, **source,
            "entry": {"kind": "native", "library": f"payload/{LIBRARY.name}"},
            "translations": list(CATALOGS),
        })
        major, minor = QT_VERSION.split(".")
        self.assertEqual(
            {key: compatibility[key] for key in ("iid", "target_os", "qt_major", "qt_minor")},
            {"iid": IID, "target_os": TARGET_OS, "qt_major": int(major), "qt_minor": int(minor)})
        self.assertIn(compatibility["target_arch"], ("x86", "x86_64", "aarch64"))
        self.assertIn(compatibility["arch_requirements"] & 0x7F, range(5))
        self.output.unlink()
        self.assertEqual(self.package().returncode, 0)
        self.assertEqual(self.output.read_bytes(), first)

    def test_build_mismatches(self):
        for old_iid in ("dev.reckless.IPlugin/7.0", "dev.reckless.IPlugin/8.0", "dev.reckless.IPlugin/9.0"):
            with self.subTest(iid=old_iid):
                self.assert_refused(self.package(iid=old_iid),
                                    f"library declares IID {IID}, the SDK declares {old_iid}")
        self.assert_refused(self.package(qt_version="5.15"), "library declares Qt")
        self.assert_refused(self.package(version="0.0.0"), "differs from project version")
        other_os = "windows" if TARGET_OS != "windows" else "linux"
        self.assert_refused(self.package(target_os=other_os), "expected a supported")
        self.assert_refused(self.package(library=Path(METADATA)), "unsupported library format")

    def test_metadata_refusals(self):
        fields = json.loads(Path(METADATA).read_text())

        def variant(**changes):
            return self.metadata(json.dumps({**fields, **changes}))

        missing = dict(fields)
        del missing["author"]
        cases = [
            (self.metadata('{"id": "a", "id": "b"}'), "duplicate metadata key"),
            (variant(extra="x"), "must contain exactly"),
            (self.metadata(json.dumps(missing)), "must contain exactly"),
            (variant(id="../x"), "invalid plugin id"),
            (variant(id=".hidden"), "invalid plugin id"),
            (variant(name=""), "metadata name must be"),
            (variant(description=" padded"), "metadata description must be"),
            (variant(author=7), "metadata author must be"),
            (variant(capabilities="feed"), "capabilities must be"),
            (variant(capabilities=["a", "a"]), "capabilities must be"),
            (variant(capabilities=[""]), "capabilities must be"),
        ]
        for metadata, message in cases:
            with self.subTest(message=message, metadata=metadata.read_text()):
                self.assert_refused(self.package(metadata=metadata), message)

    def test_translations(self):
        spanish = self.catalog("reckless_es.lang")
        english = self.catalog("reckless_en.lang", "clé=valeur\n".encode())
        self.assertEqual(self.package(translations=[spanish, english]).returncode, 0)
        with zipfile.ZipFile(self.output) as bundle:
            names = ["i18n/reckless_en.lang", "i18n/reckless_es.lang"]
            self.assertEqual(bundle.namelist()[2:], names)
            self.assertEqual(json.loads(bundle.read("manifest.json"))["translations"], names)
            self.assertEqual(bundle.read(names[0]), english.read_bytes())
        self.output.unlink()
        cases = [
            ([self.catalog("es.lang")], "is not named reckless_<locale>.lang"),
            ([self.catalog("reckless_.lang")], "is not named reckless_<locale>.lang"),
            ([self.catalog("reckless_.es.lang")], "is not named reckless_<locale>.lang"),
            ([self.catalog("reckless_e s.lang")], "is not named reckless_<locale>.lang"),
            ([self.catalog("reckless_es.json")], "is not named reckless_<locale>.lang"),
            ([spanish, self.catalog("reckless_es.lang")], "duplicate translation reckless_es.lang"),
            ([self.catalog("reckless_fr.lang", b"\xff\n")], "is not UTF-8 text"),
        ]
        for translations, message in cases:
            with self.subTest(message=message, translations=translations):
                self.assert_refused(self.package(translations=translations), message)


if __name__ == "__main__":
    unittest.main()
