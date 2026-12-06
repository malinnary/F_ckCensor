"""Изолированные проверки установщика: без sudo и изменения настоящих пакетов."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

INSTALLER = Path(__file__).with_name("install-fkc-linux.sh")


class InstallerTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="fkc-install-test-")
        self.addCleanup(self.temp.cleanup)
        self.home = Path(self.temp.name)
        self.prefix = self.home / ".local"
        self.bin = self.home / "mocks"
        self.bin.mkdir()
        self.original = self.home / "system-yamusic-rs"
        self.source = self.home / "new-client"
        self.script(self.source, 'printf "1.2.0+fkc.1\\n"')
        self.config = self.home / ".config/yamusic-rs/config.json"
        self.config.parent.mkdir(parents=True)
        self.config.write_text('{"test":"preserve settings"}')
        self.script(self.bin / "pacman", '''
case "$1" in
  -Qoq) echo "${TEST_OWNER:-yamusic-rs-bin}" ;;
  -R) printf '%s\\n' "$*" >> "$HOME/package-actions"; rm -- "$FKC_SYSTEM_BINARY" ;;
  *) exit 99 ;;
esac''')
        self.script(self.bin / "sudo", '[[ ! -e "$HOME/deny-sudo" ]] || exit 1\nexec "$@"')
        self.env = {**os.environ, "HOME": str(self.home), "PATH": str(self.bin) + ":" + os.environ["PATH"], "FKC_SYSTEM_BINARY": str(self.original)}

    def script(self, path, body):
        path.write_text("#!/usr/bin/env bash\nset -e\n" + body + "\n")
        path.chmod(0o755)

    def run_install(self, mode=None):
        args = ["bash", str(INSTALLER), "--binary", str(self.source)]
        if mode:
            args += ["--mode", mode]
        return subprocess.run(args, env=self.env, stdin=subprocess.DEVNULL, capture_output=True, text=True)

    def assert_config_preserved(self):
        self.assertEqual(self.config.read_text(), '{"test":"preserve settings"}')

    def run_interactive(self, choice):
        master, slave = os.openpty()
        try:
            process = subprocess.Popen(["bash", str(INSTALLER), "--binary", str(self.source)], env=self.env,
                                       stdin=slave, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            os.close(slave)
            os.write(master, (choice + "\n").encode())
            stdout, stderr = process.communicate(timeout=10)
            self.assertEqual(process.returncode, 0, stderr)
            self.assertIn("1) Оставить оригинал", stdout)
            self.assertIn("2) Полностью заменить", stdout)
        finally:
            os.close(master)

    def test_interactive_keep_original(self):
        self.script(self.original, "exit 0")
        self.run_interactive("1")
        self.assertTrue(self.original.exists())
        self.assertEqual((self.prefix / "lib/yamusic-rs-fkc/install-mode").read_text().strip(), "side-by-side")
        self.assert_config_preserved()

    def test_interactive_replace_original(self):
        self.script(self.original, "exit 0")
        self.run_interactive("2")
        self.assertFalse(self.original.exists())
        self.assertEqual((self.prefix / "lib/yamusic-rs-fkc/install-mode").read_text().strip(), "replace")
        self.assert_config_preserved()

    def test_unknown_package_is_never_removed(self):
        self.script(self.original, "exit 0")
        self.env["TEST_OWNER"] = "bash"
        result = self.run_install("replace")
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue(self.original.exists())
        self.assertFalse((self.home / "package-actions").exists())
        self.assertIn("Отказ от удаления постороннего пакета", result.stderr)

    def test_clean_install(self):
        result = self.run_install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.prefix / "share/applications/yamusic-rs-fkc.desktop").exists())
        self.assertFalse((self.home / "package-actions").exists())
        self.assert_config_preserved()

    def test_side_by_side_does_not_remove_original(self):
        self.script(self.original, "exit 0")
        result = self.run_install("side-by-side")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(self.original.exists())
        self.assertFalse((self.home / "package-actions").exists())
        self.assert_config_preserved()

    def test_replace_removes_only_selected_package_and_uses_one_launcher(self):
        self.script(self.original, "exit 0")
        self.assertEqual(self.run_install("side-by-side").returncode, 0)
        result = self.run_install("replace")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.original.exists())
        self.assertEqual((self.home / "package-actions").read_text().strip(), "-R --noconfirm -- yamusic-rs-bin")
        apps = list((self.prefix / "share/applications").glob("*.desktop"))
        self.assertEqual([p.name for p in apps], ["yamusic-rs.desktop"])
        version = subprocess.check_output([str(self.prefix / "bin/yamusic-rs"), "--version"], env=self.env, text=True)
        self.assertIn("1.2.0+fkc.1", version)
        self.assert_config_preserved()

    def test_existing_original_requires_explicit_noninteractive_choice(self):
        self.script(self.original, "exit 0")
        result = self.run_install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("укажите --mode", result.stderr)
        self.assertTrue(self.original.exists())
        self.assertFalse((self.home / "package-actions").exists())

    def test_denied_admin_access_keeps_working_installation(self):
        self.script(self.original, "exit 0")
        self.assertEqual(self.run_install("side-by-side").returncode, 0)
        installed = self.prefix / "lib/yamusic-rs-fkc/yamusic-rs"
        before = installed.read_bytes()
        self.script(self.source, 'printf "next version\\n"')
        (self.home / "deny-sudo").touch()
        result = self.run_install("replace")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(installed.read_bytes(), before)
        self.assertTrue(self.original.exists())
        self.assert_config_preserved()


if __name__ == "__main__":
    unittest.main(verbosity=2)
