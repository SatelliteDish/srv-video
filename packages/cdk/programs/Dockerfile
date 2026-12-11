# Builds the programs for AWS, needing nothing on the machine but Docker. Static binaries, so they
# don't depend on what the machine they're built on has. srv-cdk uses this to build from source, and
# releases use it for what they publish:
#
#   docker build -f packages/cdk/programs/Dockerfile --target lambda --output type=local,dest=out .
#   docker build -f packages/cdk/programs/Dockerfile --target host -t srv-aws .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc g++ make perl cmake linux-headers
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p srv-aws -p srv-convert

# The Lambda function, as a file named what Lambda looks for.
FROM scratch AS lambda
COPY --from=build /src/target/release/srv-aws /bootstrap

# Everything that runs in a container: the server, and conversions, which are srv-convert instead.
# This image includes ffmpeg from Alpine, built with GPL parts such as x264.
FROM alpine:3 AS host
RUN apk add --no-cache ffmpeg ca-certificates && adduser -D srv
COPY --from=build /src/target/release/srv-aws /src/target/release/srv-convert /usr/local/bin/
USER srv
ENV SRV_AWS_ROLE=server
EXPOSE 8080
ENTRYPOINT ["srv-aws"]
