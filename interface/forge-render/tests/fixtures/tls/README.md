# TEST FIXTURES: NOT SECRETS

Test-only TLS material for `tests/wss.rs`: a CA (`ca.pem`, its key discarded) and a certificate
for `localhost` / `127.0.0.1` it signed (`server.pem`, key `server.key`). Nothing trusts these
outside the test, which names `ca.pem` as the remote's `ca`. Valid for 100 years.

`server.key` is a private key on purpose: a TLS test needs one. It protects nothing, and nothing
outside this test trusts its certificate.
