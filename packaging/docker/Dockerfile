# Tive on a server, without a screen: the bridge, for the apps and for `tive`.
#
#   docker build -f packaging/docker/Dockerfile -t tive .
#   docker run -d --name tive -v tive:/home/tive --restart unless-stopped tive
#   docker exec -it tive tive pair      # and scan it, or paste the link into another computer
#
# Agents are not in it, as each has its own terms and its own sign-in. They go into the
# home, which is a volume and stays: docker exec -it tive bash
FROM rust:1-bookworm AS build
RUN apt-get update -qq && apt-get install -y -qq clang cmake pkg-config >/dev/null
WORKDIR /tive
# Both compilers of the same kind, or whisper.cpp asks the one for what the other knows.
ENV CC=clang CXX=clang++
COPY . .
# `dev` builds in a third of the time, to try something.
ARG PROFILE=release
RUN --mount=type=cache,target=/usr/local/cargo/registry cargo build --profile $PROFILE --locked -p tive-bridge --bin tive-bridge \
 && install -s target/$([ $PROFILE = dev ] && echo debug || echo $PROFILE)/tive-bridge /tive-bridge

FROM debian:bookworm-slim
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
    bash ca-certificates curl git iproute2 openssh-client procps tini >/dev/null && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --shell /bin/bash tive
COPY --from=build /tive-bridge /usr/local/bin/tive-bridge
RUN ln -s tive-bridge /usr/local/bin/tive
USER tive
WORKDIR /home/tive
VOLUME /home/tive
ENV PORT=8787 PI_CWD=/home/tive TIVECODE_OWNER=docker PATH=/home/tive/.local/bin:/usr/local/bin:/usr/bin:/bin
HEALTHCHECK --interval=30s CMD curl -fsS http://127.0.0.1:8787/health
# Something has to look after what agents leave behind.
ENTRYPOINT ["tini", "--", "tive-bridge"]
