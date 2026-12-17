# Local Linux media verification; the catalog scanner does not need FFmpeg.
ARG BASE_IMAGE=python:3.14-slim-trixie@sha256:03d49e06b761277805c529646a538515c22d7b1e2240fc62b704b0e027a2ae2e
FROM ${BASE_IMAGE}
USER root
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && ffmpeg -hide_banner -protocols | grep -Eq '^[[:space:]]+fd[[:space:]]*$'
