# A host in one image: the server, srv-host to manage it, and ffmpeg to convert videos.
#
#   docker build -f packaging/docker/Dockerfile -t srv .
#
# This image includes ffmpeg from Alpine, built with GPL parts such as x264.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc g++ make perl cmake linux-headers
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p srv-daemon -p srv-host

FROM alpine:3
RUN apk add --no-cache ffmpeg ca-certificates && adduser -D -h /data srv
COPY --from=build /src/target/release/srv-daemon /src/target/release/srv-host /usr/local/bin/
USER srv
# Everything that needs keeping goes in one place, and settings stay beside the data.
ENV HOME=/data XDG_CONFIG_HOME=/data/config XDG_DATA_HOME=/data/share SRV_DATA_DIR=/data/host SRV_SERVER__BIND=0.0.0.0
VOLUME /data
EXPOSE 8080 8443
HEALTHCHECK --start-period=30s CMD ["srv-host", "server", "status", "--quiet"]
ENTRYPOINT ["srv-daemon"]
