# elevenlabs-cli

ElevenLabs API CLI generated from ElevenLabs API reference pages.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/radjathaher/elevenlabs-cli/main/scripts/install.sh | bash
```

## Auth

```sh
export ELEVENLABS_API_KEY="..."
```

The CLI also falls back to `/run/secrets/ELEVENLABS_API_KEY`.

## Usage

```sh
elevenlabs list
elevenlabs describe text-to-speech convert
elevenlabs tts --text "Hello" --out hello.mp3
elevenlabs text-to-speech convert --voice-id JBFqnCBsd6RMkjVDRZzb --text "Hello" --out hello.mp3
```

Pass object/array arguments as JSON strings or `@file`. Binary API responses require `--out` unless `--stdout-binary` is set.

## Generate schema

```sh
uv run --with pyyaml tools/gen_command_tree.py
```
