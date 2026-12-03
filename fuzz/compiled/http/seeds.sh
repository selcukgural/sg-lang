# The first corpus of `http` compiled: requests, alone and one after another, with the default limits
# (a first byte of 0) and the small ones (1).  bash seeds.sh <repository> <corpus>
set -euo pipefail
i=0
for request in \
  'GET / HTTP/1.1\r\nHost: a\r\n\r\n' \
  'POST /a HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\n\r\nabcGET /b HTTP/1.1\r\nHost: a\r\n\r\n' \
  'POST /c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n' \
  'GET /d HTTP/1.0\r\n\r\n' \
  'HEAD /e HTTP/1.1\r\nHost: a\r\nConnection: close\r\nX-Many: 1\r\nX-Many: 2\r\n\r\n' \
  'POST /f HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\nok' \
  'GET http://a/g?x=1 HTTP/1.1\r\nHost: a\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n'; do
  for limits in '\000' '\001'; do
    i=$((i + 1)); printf "%b%b" "$limits" "$request" > "$2/seed-$i"
  done
done
