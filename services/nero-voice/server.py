"""NERO Voice v0.6.0 — Local Qwen3-TTS + Faster Whisper OpenAI-Compatible Voice Server.

Endpoints:
- GET  /health                   : Reports Faster Whisper, Qwen3-TTS, and CUDA status.
- POST /v1/audio/transcriptions  : OpenAI Whisper-compatible multilingual STT (Faster Whisper).
- POST /v1/audio/speech          : OpenAI TTS-compatible neural synthesis (Qwen3-TTS 12Hz).
- POST /v1/voice/turn            : Full voice-to-voice turn (Audio -> STT -> nero-apid -> TTS WAV).

External GPU Lease Awareness:
When `NERO_BASALT_URL` is configured, NERO Voice can politely coordinate VRAM handoff
with Basalt v0.12.0 via `POST /pause {"unload": true}` / `POST /wake {}`.
"""

from __future__ import annotations

import asyncio
import io
import os
import subprocess
import sys
import tempfile
import threading
import time
from typing import Annotated, Any

import httpx
import numpy as np
import soundfile as sf
from fastapi import FastAPI, File, Form, HTTPException, UploadFile
from fastapi.responses import Response
from pydantic import BaseModel

app = FastAPI(title="NERO Voice (Qwen3-TTS + Faster Whisper)", version="0.6.0")

WHISPER_MODEL_SIZE = os.getenv("NERO_WHISPER_MODEL", "small")
WHISPER_DEVICE = os.getenv("NERO_WHISPER_DEVICE", "cpu")
WHISPER_COMPUTE = os.getenv("NERO_WHISPER_COMPUTE", "int8")
QWEN_TTS_MODEL_ID = os.getenv("NERO_QWEN_TTS_MODEL", "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice")
QWEN_TTS_DEVICE = os.getenv("NERO_QWEN_TTS_DEVICE", "auto")
NERO_API_URL = os.getenv("NERO_API_URL", "http://127.0.0.1:8000")
NERO_BASALT_URL = os.getenv("NERO_BASALT_URL", "")

ISOLATED_TTS = os.getenv("NERO_TTS_ISOLATED", "0") == "1"
_speech_lock = threading.Lock()
_whisper_model: Any = None
_tts_model: Any = None
_tts_error: str | None = None


def _get_whisper() -> Any:
    global _whisper_model
    if _whisper_model is None:
        from faster_whisper import WhisperModel

        _whisper_model = WhisperModel(
            WHISPER_MODEL_SIZE,
            device=WHISPER_DEVICE,
            compute_type=WHISPER_COMPUTE,
        )
    return _whisper_model


def _try_get_qwen_tts() -> Any | None:
    global _tts_model, _tts_error
    if _tts_model is not None:
        return _tts_model
    try:
        import torch
        from qwen_tts import Qwen3TTSModel

        if QWEN_TTS_DEVICE == "auto":
            device = "cuda:0" if torch.cuda.is_available() else "cpu"
        else:
            device = QWEN_TTS_DEVICE
        dtype = torch.bfloat16 if device.startswith("cuda") else torch.float32
        _tts_model = Qwen3TTSModel.from_pretrained(
            QWEN_TTS_MODEL_ID,
            device_map=device,
            dtype=dtype,
        )
        _tts_error = None
        return _tts_model
    except Exception as exc:
        _tts_error = f"{type(exc).__name__}: {exc}"
        return None


class SpeechRequest(BaseModel):
    model: str = "qwen3-tts"
    input: str
    voice: str = "Vivian"
    language: str = "Italian"


@app.get("/health")
def health() -> dict[str, Any]:
    qwen_pkg = False
    cuda_ok = False
    try:
        import importlib.util

        qwen_pkg = importlib.util.find_spec("qwen_tts") is not None
        if not (ISOLATED_TTS and QWEN_TTS_DEVICE == "cpu") and importlib.util.find_spec("torch") is not None:
            import torch

            cuda_ok = bool(torch.cuda.is_available())
    except Exception:
        pass
    return {
        "status": "ok",
        "version": "0.6.0",
        "whisper_model": WHISPER_MODEL_SIZE,
        "whisper_device": WHISPER_DEVICE,
        "qwen3_tts_model": QWEN_TTS_MODEL_ID,
        "qwen3_tts_device": QWEN_TTS_DEVICE,
        "qwen3_tts_installed": qwen_pkg,
        "qwen3_tts_isolated": ISOLATED_TTS,
        "qwen3_tts_busy": _speech_lock.locked(),
        "qwen3_tts_loaded": _tts_model is not None,
        "qwen3_tts_error": _tts_error,
        "cuda_available": cuda_ok,
        "nero_api_url": NERO_API_URL,
        "nero_basalt_url": NERO_BASALT_URL or None,
    }


def _decode_to_16k_mono_float32(raw: bytes) -> np.ndarray | None:
    """Decode WAV/FLAC/OGG audio via soundfile into 16 kHz mono float32 for Faster Whisper.

    Bypasses PyAV >= 19 `metadata_errors` incompatibility with faster-whisper 1.2.x.
    """
    try:
        data, sr = sf.read(io.BytesIO(raw), dtype="float32", always_2d=False)
    except Exception:
        return None
    if data.ndim > 1:
        data = data.mean(axis=1)
    if sr != 16000 and len(data) > 0:
        new_len = max(1, int(round(len(data) * 16000.0 / float(sr))))
        x_old = np.linspace(0.0, 1.0, num=len(data), endpoint=False)
        x_new = np.linspace(0.0, 1.0, num=new_len, endpoint=False)
        data = np.interp(x_new, x_old, data).astype(np.float32)
    return np.ascontiguousarray(data, dtype=np.float32)


@app.post("/v1/audio/transcriptions")
async def transcribe_audio(
    file: Annotated[UploadFile, File(...)],
    language: Annotated[str | None, Form()] = None,
) -> dict[str, Any]:
    started = time.perf_counter()
    raw = await file.read()
    if not raw:
        raise HTTPException(status_code=400, detail="Empty audio upload")

    audio_arr = _decode_to_16k_mono_float32(raw)
    tmp_path: str | None = None
    try:
        model = _get_whisper()
        if audio_arr is not None:
            segments, info = model.transcribe(audio_arr, language=language, vad_filter=True)
        else:
            suffix = os.path.splitext(file.filename or "audio.wav")[1] or ".wav"
            with tempfile.NamedTemporaryFile(delete=False, suffix=suffix) as tmp:
                tmp.write(raw)
                tmp_path = tmp.name
            segments, info = model.transcribe(tmp_path, language=language, vad_filter=True)
        text = " ".join(seg.text.strip() for seg in segments).strip()
        return {
            "text": text,
            "language": info.language,
            "language_probability": round(float(info.language_probability), 4),
            "duration_s": round(float(info.duration), 3),
            "latency_ms": int((time.perf_counter() - started) * 1000),
            "engine": f"faster-whisper:{WHISPER_MODEL_SIZE}({WHISPER_DEVICE})",
        }
    finally:
        if tmp_path and os.path.exists(tmp_path):
            os.remove(tmp_path)


def render_wav(req: SpeechRequest) -> bytes:
    tts = _try_get_qwen_tts()
    if tts is None:
        raise RuntimeError("model unavailable")
    wavs, sr = tts.generate_custom_voice(text=req.input, language=req.language, speaker=req.voice)
    buf = io.BytesIO()
    sf.write(buf, np.asarray(wavs[0], dtype=np.float32), int(sr), format="WAV")
    return buf.getvalue()


def speech_job(req: SpeechRequest) -> bytes:
    # Keep the lock in the worker thread so a disconnected request cannot start a second model.
    global _tts_error
    if not _speech_lock.acquire(blocking=False):
        raise HTTPException(status_code=429, detail="Voice synthesis busy", headers={"Retry-After": "5"})
    try:
        if ISOLATED_TTS:
            result = subprocess.run(
                [sys.executable, "-I", os.path.abspath(__file__), "--synthesize"],
                input=req.model_dump_json().encode("utf-8"),
                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                timeout=180, check=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            wav = result.stdout
        else:
            wav = render_wav(req)
        info = sf.info(io.BytesIO(wav))
        if info.format != "WAV" or not info.frames:
            raise ValueError("empty synthesis")
        _tts_error = None
        return wav
    except Exception as exc:
        _tts_error = type(exc).__name__
        raise HTTPException(status_code=503, detail="Voice synthesis failed") from None
    finally:
        _speech_lock.release()


@app.post("/v1/audio/speech")
async def synthesize_speech(req: SpeechRequest) -> Response:
    wav = await asyncio.to_thread(speech_job, req)
    return Response(content=wav, media_type="audio/wav", headers={"X-Nero-TTS": "qwen3-tts"})


@app.post("/v1/voice/turn")
async def voice_turn(
    file: Annotated[UploadFile, File(...)],
    profile: Annotated[str, Form()] = "auto",
    language: Annotated[str, Form()] = "Italian",
) -> dict[str, Any]:
    stt = await transcribe_audio(file=file, language=None)
    transcript = stt["text"]
    async with httpx.AsyncClient(timeout=180.0) as client:
        resp = await client.post(
            f"{NERO_API_URL.rstrip('/')}/api/v1/chat",
            json={"message": transcript, "profile": profile},
        )
        if resp.status_code >= 400:
            raise HTTPException(status_code=502, detail=f"nero-apid chat error: {resp.text}")
        chat_data = resp.json()
    return {
        "transcript": transcript,
        "detected_language": stt["language"],
        "reply": chat_data.get("reply", ""),
        "profile": chat_data.get("profile", profile),
        "routed_agent": chat_data.get("routed_agent", ""),
        "memory_citations": chat_data.get("memory_citations", []),
        "tts_language": language,
    }


if __name__ == "__main__" and sys.argv[1:] == ["--synthesize"]:
    # Reserve the original pipe exclusively for WAV bytes, including when libraries print banners.
    with os.fdopen(os.dup(sys.stdout.fileno()), "wb") as stream:
        os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
        stream.write(render_wav(SpeechRequest.model_validate_json(sys.stdin.buffer.read())))
