#!/bin/bash
# Ubuntu's packages for a job: `bash .github/apt.sh NAME...`
#
# GitHub's mirror stands still now and then, and apt-get waits for it as long as the job may
# run. Here what is loaded has an end: after it, or after half a minute without a byte, it is
# tried again, going on with what is there. Only then is it installed, which loads nothing.
set -u
get=(sudo timeout --kill-after=10 180 apt-get -q -o Acquire::Retries=3
     -o Acquire::http::Timeout=30 -o Acquire::https::Timeout=30 -o DPkg::Lock::Timeout=60)
for try in 1 2 3 4; do
  if "${get[@]}" update && "${get[@]}" install -y --no-install-recommends --download-only "$@"; then
    exec sudo apt-get -q install -y --no-install-recommends --no-download "$@"
  fi
  echo "::notice::Ubuntu's packages did not come (try $try)"
  sleep 10
done
exit 1
