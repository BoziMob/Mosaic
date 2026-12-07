# Example application telemetry service

This independent Qt Core process writes a synthetic snapshot immediately at startup and then once per second. It has no inputs from the application or hardware. Temperature follows a deterministic 20–40 °C cycle based on the sequence number.

The service atomically replaces `/run/example-application/telemetry.json`. Each JSON snapshot has this schema:

| Field            | Type    | Meaning                                                                        |
| ---------------- | ------- | ------------------------------------------------------------------------------ |
| `schema_version` | integer | Contract version, currently `1`.                                               |
| `sequence`       | integer | Nonnegative count, starting at `0` and increasing after each successful write. |
| `temperature_c`  | number  | Synthetic temperature from 20 through 40 °C.                                   |
| `timestamp_ms`   | integer | Snapshot creation time in Unix epoch milliseconds.                             |

Consumers should open the path for each update and parse the complete JSON document. The file is replaced atomically and has mode `0644` so other local processes can read it. The parent directory is supplied by systemd's `RuntimeDirectory`. The executable does not create missing directories. Write failures are reported to stderr and terminate the service with a nonzero status.

The installed service unit runs `/usr/bin/example-application-telemetry` and creates `/run/example-application`. For local use, the output path can be overridden:

```sh
example-application-telemetry --output /tmp/telemetry.json
```

To post a single critical inspection alert, run the executable with
`--post-notification`. It exits after the system bus reply. The
[notification guide](../../../../docs/notifications.rst) shows how to run it
under the installed telemetry service account.

For the native contract test, first install the Mosaic notification client as
described in that guide. Run from the repository root:

```sh
cmake -S apps/example-application/services/telemetry -B /tmp/example-application-telemetry-build -DBUILD_TESTING=ON \
  -DCMAKE_PREFIX_PATH="$PWD/build/notification-sdk"
cmake --build /tmp/example-application-telemetry-build
ctest --test-dir /tmp/example-application-telemetry-build --output-on-failure
```
