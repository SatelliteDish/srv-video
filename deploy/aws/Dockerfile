# Builds the programs for AWS, needing nothing on the machine but Docker. Static binaries, so they
# don't depend on what the machine they're built on has.
#
#   docker build -f deploy/aws/Dockerfile --target lambda --output type=local,dest=out .
#   docker build -f deploy/aws/Dockerfile --target convert -t srv-convert .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc g++ make perl cmake linux-headers
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p srv-lambda -p srv-convert

# The Lambda function, as a file named what Lambda looks for.
FROM scratch AS lambda
COPY --from=build /src/target/release/srv-lambda /bootstrap

# The conversion task, with ffmpeg beside it.
FROM alpine:3 AS convert
RUN apk add --no-cache ffmpeg ca-certificates
COPY --from=build /src/target/release/srv-convert /usr/local/bin/srv-convert
ENTRYPOINT ["/usr/local/bin/srv-convert"]
