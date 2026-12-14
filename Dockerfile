# Beaver in a container. `compose.yaml` opens its ports on the loopback address of the host only.
FROM rust:1.98.1-bookworm@sha256:93ce27a88655056a51dbdd8f5f2d7ddc071c7b0070fb288a37b5a285fc83971e AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p tessovix-beaver

FROM debian:bookworm-20261104-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc
# The proxy checks the certificates of the providers with this bundle.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=build /src/target/release/beaver /usr/local/bin/beaver
# Only this user can open these directories. A new named volume gets the same owner and mode.
# compose.yaml passes the user of the container. After a change of user, remove the old volumes.
ARG BEAVER_UID=1000
ARG BEAVER_GID=1000
RUN mkdir -p /home/beaver/.config/beaver /home/beaver/.local/share/beaver \
    && chown ${BEAVER_UID}:${BEAVER_GID} /home/beaver/.config/beaver /home/beaver/.local/share/beaver \
    && chmod 0700 /home/beaver/.config/beaver /home/beaver/.local/share/beaver
ENV HOME=/home/beaver BEAVER_CONTAINER=1
WORKDIR /home/beaver
USER ${BEAVER_UID}:${BEAVER_GID}
CMD ["beaver", "--no-open"]
