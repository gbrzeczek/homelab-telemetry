# The official Collector with this configuration, and a data folder that it may write to.
# The server adds its health checks as a second file: /etc/otelcol/checks.yaml.
FROM busybox:1.37 AS folder
RUN mkdir /data

FROM otel/opentelemetry-collector-contrib:0.167.0
COPY --from=folder --chown=10001:10001 /data /var/lib/otelcol
COPY config.yaml /etc/otelcol/config.yaml
VOLUME /var/lib/otelcol
ENV GOMEMLIMIT=200MiB
CMD ["--config", "/etc/otelcol/config.yaml", "--config", "/etc/otelcol/checks.yaml"]
