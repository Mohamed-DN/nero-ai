"""Run with the Voice environment, without loading model weights."""
import importlib.util
import io
import unittest
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("voice", Path(__file__).parents[1] / "services/nero-voice/server.py")
voice = importlib.util.module_from_spec(spec)
try:
    spec.loader.exec_module(voice)
except ModuleNotFoundError as error:
    raise unittest.SkipTest("Voice dependencies unavailable") from error


class SpeechTest(unittest.TestCase):
    def test_isolation(self):
        req = voice.SpeechRequest(input="private sample")
        buf = io.BytesIO()
        voice.sf.write(buf, [0.2, 0.1], 24000, format="WAV")
        with patch.object(voice, "ISOLATED_TTS", True), patch.object(voice.subprocess, "run") as run:
            run.return_value.stdout = b"invalid"
            with self.assertRaises(voice.HTTPException) as err:
                voice.speech_job(req)
            self.assertEqual(err.exception.status_code, 503)
            run.return_value.stdout = buf.getvalue()
            self.assertEqual(voice.speech_job(req), buf.getvalue())
            self.assertNotIn(req.input, str(run.call_args.args))
            self.assertIn(req.input.encode(), run.call_args.kwargs["input"])
            with voice._speech_lock, self.assertRaises(voice.HTTPException) as err:
                voice.speech_job(req)
            self.assertEqual(err.exception.status_code, 429)
            self.assertEqual(run.call_count, 2)


if __name__ == "__main__":
    unittest.main()
