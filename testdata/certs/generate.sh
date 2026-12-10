#!/bin/sh
# How the PEM fixtures next to this file were made (Wave 39b, run locally 2026-12-10 with
# OpenSSL 3.5.5, no network). Fictional names only. Keys are made in a throw-away directory and
# are NOT kept: only the certificates are committed. The dates are chosen against the fixture
# clock of `FixtureBackend` (`fixture_epoch()` = 2027-01-15T08:00:00Z). Usage: sh generate.sh <empty work dir>
# The expected values in the tests are read from `openssl x509 -noout -text` (see expected.txt).
set -e
cd "$1"
ca() { # name subject
  openssl ecparam -name prime256v1 -genkey -noout -out "$1.key"
  openssl req -new -x509 -key "$1.key" -subj "$2" -out "$1.pem" \
    -not_before 20200101000000Z -not_after 20400101000000Z \
    -addext basicConstraints=critical,CA:TRUE
}
ca root "/O=Example Org/CN=Example Root CA"
openssl ecparam -name prime256v1 -genkey -noout -out inter.key
openssl req -new -key inter.key -subj "/O=Example Org/CN=Example Issuing CA R2" -out inter.csr
printf 'basicConstraints=critical,CA:TRUE,pathlen:0\n' > inter.ext
openssl x509 -req -in inter.csr -CA root.pem -CAkey root.key -CAcreateserial -out inter.pem \
  -not_before 20200101000000Z -not_after 20380101000000Z -extfile inter.ext
leaf() { # file keyspec subject san notbefore notafter issuer-cert issuer-key
  case "$2" in
    rsa2048) openssl genrsa -out "$1.key" 2048 ;;
    p256) openssl ecparam -name prime256v1 -genkey -noout -out "$1.key" ;;
    p384) openssl ecparam -name secp384r1 -genkey -noout -out "$1.key" ;;
  esac
  openssl req -new -key "$1.key" -subj "$3" -out "$1.csr"
  printf 'subjectAltName=%s\n' "$4" > "$1.ext"
  openssl x509 -req -in "$1.csr" -CA "$7" -CAkey "$8" -CAcreateserial -out "$1.crt" \
    -not_before "$5" -not_after "$6" -extfile "$1.ext"
}
leaf pay rsa2048 "/CN=pay.example.com" "DNS:pay.example.com" 20261017000000Z 20270122000000Z inter.pem inter.key
cat pay.crt inter.pem > pay-chain.pem
leaf shop p256 "/CN=shop.example.com" "DNS:shop.example.com,DNS:api.example.com,IP:10.0.0.7" 20261117000000Z 20270216000000Z inter.pem inter.key
cat shop.crt inter.pem > shop-chain.pem
leaf checkout p256 "/CN=checkout-api.checkout.svc" "DNS:checkout-api.checkout.svc,DNS:checkout-api" 20261009000000Z 20270409000000Z root.pem root.key
cp checkout.crt checkout-leaf.pem
leaf old p384 "/CN=old.example.com" "DNS:old.example.com" 20261014000000Z 20270112000000Z inter.pem inter.key
cat old.crt inter.pem > old-chain.pem
# SAN-only: an empty subject, the names only in the SAN extension (RFC 5280 4.1.2.6).
leaf wild p256 "/" "DNS:*.staging.example.com" 20261201000000Z 20270301000000Z inter.pem inter.key
cat wild.crt inter.pem > wild-chain.pem
