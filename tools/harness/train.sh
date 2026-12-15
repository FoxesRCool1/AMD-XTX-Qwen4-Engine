#!/usr/bin/env bash
# No collection or grading. Copy only development observations and protocol.
set -euo pipefail
cd "$(dirname "$0")/../.."
umask 077
name=${1:-harness}
[[ $name =~ ^harness[-_a-zA-Z0-9]*$ ]]
dir=runs/decision/$name
[[ ! -e $dir && ! -L $dir ]]
cargo build --offline --locked --release -p decision --features blink
run=./tools/decision/run
"$run" assets --verify
if [[ -n ${2:-} ]]; then
    "$run" merge-replication --plan runs/decision/pilot --source "$2" --out "$dir"
else
    mkdir "$dir"
    cp -r runs/decision/pilot/{plan.json,lock.json,features,feature-identity.json,controls,retries,images.json,jobs} "$dir/"
fi
"$run" audit --plan "$dir"
"$run" train --plan "$dir" --models ngram,blink-linear,blink-mlp
"$run" train-upstream --plan "$dir" --models ngram,blink-linear,blink-mlp
"$run" evaluate --plan "$dir" --split validation
"$run" export --plan "$dir" --model blink-linear --out "$dir/diagnostic"
"$run" replay --plan "$dir" --bundle "$dir/diagnostic" --mode shadow --split validation
for n in 1 2; do
    "$run" bench-router --plan "$dir" --threads "$n" --lengths 16,64,256 --out "$dir/router-$n.json"
done
