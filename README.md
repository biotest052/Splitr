# Splitr
A fast, modern desktop audio separation tool with multiple separation modes, an intuitive interface, and minimal startup time.

## Separation device

SPLITR lets Audio Separator choose a compatible accelerator at job start. On Linux, NVIDIA acceleration requires a compatible driver and the upstream GPU worker setup. A CPU-only setup also works. If CUDA fails to initialize or runs out of memory, SPLITR retries the job once on CPU and shows the retry in Jobs. [Audio Separator installation guide](https://github.com/nomadkaraoke/python-audio-separator#installation)
