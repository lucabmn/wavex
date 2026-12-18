import io
import sys
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).parent))
with patch.dict(sys.modules, {"grp": Mock(), "fcntl": Mock()}):
    import supervise
    import enrollment


class GuestTests(unittest.TestCase):
    def test_engine_gets_docker_socket_group(self):
        with patch.object(supervise.grp, "getgrnam") as group, patch.object(supervise.subprocess, "Popen") as start:
            group.return_value.gr_gid = 4321
            supervise.launch({})
            group.assert_called_once_with("docker")
            self.assertEqual(start.call_args.kwargs["extra_groups"], [4321])
            self.assertEqual(start.call_args.kwargs["user"], "wavex")

    def test_docker_leaves_a_live_daemon_alone(self):
        with patch.object(supervise, "docker_running", return_value=True), patch.object(
            supervise.subprocess, "Popen"
        ) as start, patch.object(Path, "unlink") as remove:
            supervise.start_docker()
            start.assert_not_called()
            remove.assert_not_called()

    def test_docker_cleans_stale_files_and_retries_an_early_exit_once(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            pid, socket = root / "docker.pid", root / "docker.sock"
            containerd = root / "docker/containerd/containerd.pid"
            attempts = []

            def launch(*args, **kwargs):
                self.assertFalse(pid.exists() or socket.exists() or containerd.exists())
                attempts.append(args)
                pid.touch()
                socket.touch()
                return Mock()

            pid.touch()
            socket.touch()
            containerd.parent.mkdir(parents=True)
            containerd.touch()
            with patch.object(supervise, "docker_running", return_value=False), patch.object(
                supervise.subprocess, "Popen", side_effect=launch
            ):
                supervise.start_docker(root)
            self.assertEqual(attempts, [(["dockerd"],), (["dockerd"],)])

    def test_docker_is_started_once_when_it_stays_up(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(
            supervise, "docker_running", return_value=False
        ), patch.object(supervise.subprocess, "Popen") as start:
            start.return_value.wait.side_effect = [supervise.subprocess.TimeoutExpired("dockerd", 10), 0]
            supervise.start_docker(Path(temp))
            start.assert_called_once()

    def test_docker_ignores_zombies(self):
        with patch.object(supervise.subprocess, "check_output", return_value="Z dockerd\nS docker\n"):
            self.assertFalse(supervise.docker_running())
        with patch.object(supervise.subprocess, "check_output", return_value="Ssl dockerd\n"):
            self.assertTrue(supervise.docker_running())

    def test_only_known_enrollment_failures_leave_the_process(self):
        self.assertEqual(supervise.failure(b"runner: enrollment failed; retrying status=503 opaque"), 11)
        self.assertEqual(supervise.failure(b"runner: enrollment REJECTED by the edge"), 12)
        self.assertEqual(supervise.failure(b"runner: edge unreachable during enrollment; retrying"), 13)
        self.assertIsNone(supervise.failure(b"unrelated failure"))

    def test_resumed_engine_reloads_the_invitation_until_it_has_an_identity(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            marker = root / "identity"
            session = root / "session"
            session.write_text(json.dumps({"WAVEX_RUNNER_ENROLL": "old"}))
            child = Mock()
            child.stdout = io.BytesIO()
            child.poll.return_value = None

            def replace_session(env):
                self.assertEqual(env["WAVEX_RUNNER_ENROLL"], "old")
                (root / "renew").write_text("new")
                enrollment.refresh(root, marker)
                return child

            with patch.object(supervise, "IDENTITY", marker), patch.object(supervise, "SESSION", session):
                with patch.object(supervise, "launch", side_effect=replace_session), patch.object(
                    supervise.time, "sleep", side_effect=AssertionError("The old invitation is still in use")
                ):
                    supervise.run_engine()
                child.terminate.assert_called_once()
                with patch.object(supervise, "launch") as start:
                    start.return_value.stdout = None
                    supervise.run_engine()
                    env = start.call_args.args[0]
                    self.assertEqual(env["WAVEX_RUNNER_ENROLL"], "new")
                    self.assertIn(env["HOME"] + "/.local/bin", env["PATH"].split(":"))
                    self.assertIn("/usr/local/bin", env["PATH"].split(":"))
                    self.assertEqual(env["npm_config_prefix"], env["HOME"] + "/.local")
                    marker.touch()
                    supervise.run_engine()
                    self.assertNotIn("WAVEX_RUNNER_ENROLL", start.call_args.args[0])

    def test_workspace_outage_reaches_the_host_as_only_a_fixed_status(self):
        with tempfile.TemporaryDirectory() as temp:
            identity = Path(temp) / "identity"
            status = Path(temp) / "status"
            with patch.object(supervise, "IDENTITY", identity), patch.object(supervise, "FAILURE", status):
                supervise.observe(io.BytesIO(b"runner: enrollment failed; retrying status=503 opaque\n"))
            self.assertEqual(status.read_text(), "11")
            self.assertEqual(enrollment.status(identity, status), 11)
            identity.touch()
            self.assertEqual(enrollment.status(identity, status), 0)

    def test_refresh_preserves_session_and_skips_an_enrolled_guest(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            marker = root / "identity"
            session = root / "session"
            renewal = root / "renew"
            values = {"setup": {"action": "build"}, "WAVEX_RUNNER_ENROLL": "old"}
            session.write_text(json.dumps(values))
            renewal.write_text("new")
            enrollment.refresh(root, marker)
            values["WAVEX_RUNNER_ENROLL"] = "new"
            self.assertEqual(json.loads(session.read_text()), values)
            self.assertFalse(renewal.exists())
            marker.touch()
            renewal.write_text("unused")
            enrollment.refresh(root, marker)
            self.assertEqual(json.loads(session.read_text()), values)
            self.assertFalse(renewal.exists())


if __name__ == "__main__":
    unittest.main()
