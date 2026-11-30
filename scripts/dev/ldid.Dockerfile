# ldid (ad-hoc Mach-O signing on Linux) built from upstream source, pinned to a commit.
# Not packaged in Debian or Ubuntu, so it lives in this throwaway image instead of on the host.
#   docker build --platform linux/amd64 -t beatloom-ldid:procursus8 -f scripts/dev/ldid.Dockerfile scripts/dev
#   docker run --rm --platform linux/amd64 -v "$DIR":/w beatloom-ldid:procursus8 -S /w/beatloom
FROM debian:trixie-slim
ARG LDID_COMMIT=18255c55405ab1702d8677bf42018eadc76e0b87
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends ca-certificates git g++ make pkg-config libplist-dev libssl-dev >/dev/null \
 && git init -q /ldid && cd /ldid \
 && git fetch -q --depth 1 https://github.com/ProcursusTeam/ldid.git "$LDID_COMMIT" \
 && git checkout -q FETCH_HEAD \
 && test "$(git rev-parse HEAD)" = "$LDID_COMMIT" \
 && make -s \
 && install -m 755 ldid /usr/local/bin/ldid \
 && cd / && rm -rf /ldid \
 && apt-get purge -y -qq git g++ make pkg-config >/dev/null && apt-get autoremove -y -qq >/dev/null && rm -rf /var/lib/apt/lists/*
ENTRYPOINT ["/usr/local/bin/ldid"]
