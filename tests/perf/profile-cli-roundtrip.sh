#!/usr/bin/env bash
# Gated perf of N short-lived CLI round trips against one private bwrap server.
# Clients are counted through the in-sandbox driver (children inherit counters);
# the server is attached separately. The window is opened/closed with perf
# --control acks, so setup and teardown are excluded.
set -euo pipefail

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
ROOT=$(readlink -f "$SCRIPT_DIR/../..")
# shellcheck source=tests/lib/sandbox.sh
source "$ROOT/tests/lib/sandbox.sh"
# The pane emitter the --load scenes share with workload.py.
emitter="$SCRIPT_DIR/pane_workload.py"

usage='usage: profile-cli-roundtrip.sh --binary PATH --mode stat|split|sys|record|insn|cycles|faults|wake|bt --count N --output NEW_DIR
       [--command display|show] [--load none|control|throughput] [--delay SECONDS]
       [--ld-library-path PATHS]   (for the fixed C tmux, which links ncurses/libevent)
--load control reproduces the slow-control scene: the pane emits 8 MiB in 64 KiB
chunks every 20 ms while a -C client whose stdout is never read stays attached.
--load throughput reproduces the single-pane throughput scene instead of the CLI
loop: the pane emits 16 MiB at full speed and the driver polls list-panes every
5 ms until the pane is dead (--count is ignored; the duration goes to
throughput-ns.txt).'
binary='' mode='' count='' output='' command=display load=none delay=0 library_path=''
while (( $# )); do
    case $1 in
        --binary) binary=$2 ;; --mode) mode=$2 ;; --count) count=$2 ;;
        --output) output=$2 ;; --command) command=$2 ;;
        --load) load=$2 ;; --delay) delay=$2 ;; --ld-library-path) library_path=$2 ;;
        *) printf '%s\n' "$usage" >&2; exit 2 ;;
    esac
    shift 2
done
[[ -n $binary && $mode =~ ^(stat|split|sys|record|insn|cycles|faults|wake|bt)$ && $count =~ ^[1-9][0-9]*$ && $output == /* ]] \
    || { printf '%s\n' "$usage" >&2; exit 2; }
[[ $command =~ ^(display|show)$ && $load =~ ^(none|control|throughput)$ && $delay =~ ^[0-9]+(\.[0-9]+)?$ ]] \
    || { printf '%s\n' "$usage" >&2; exit 2; }
[[ ! -e $output ]] || { printf 'ERROR output exists: %s\n' "$output" >&2; exit 2; }
PERF=$(command -v perf)

log() { printf '%s %s\n' "$(date -u +%H:%M:%S.%N)" "$*" | tee -a "$output/trace.log" >&2; }

mkdir -p "$output"
sandbox_new_run cli-roundtrip
run=$SANDBOX_RUN_ROOT
echo "$run" >"$output/run-root.txt"
mkdir "$run/bin"
cp -- "$(sandbox_resolve_binary "$binary")" "$run/bin/tmux"
chmod 0555 "$run/bin/tmux"
sha256sum "$run/bin/tmux" >"$output/binary.sha256"
mkfifo "$run/go.fifo" "$run/stop.fifo"
log "stage=setup mode=$mode count=$count command=$command load=$load delay=$delay sha=$(cut -d' ' -f1 "$output/binary.sha256")"

case $command in
    display) cli_args="display-message -p -t =bench: '#{window_width}x#{window_height}'" ;;
    show) cli_args="show-options -gqv @missing-option" ;;
esac
pane_command="'exec sleep 600'" load_setup='' load_start=''
if [[ $load == control ]]; then
    # Same emitter and arguments as the matrix's slow_control_measurement.
    pane_command="'/usr/bin/python3 $emitter emit --bytes 8388608 --chunk-bytes 65536 --interval-seconds 0.02 --gate /tmp/work/start.gate'"
    load_setup=$(cat <<'LOAD'
$t -S $s -f /dev/null set-option -g remain-on-exit on
# The -C client reads commands from a fifo the driver keeps open; its stdout
# is never read. Like the matrix, pause and then continue the pane first.
mkfifo /tmp/work/control.in
exec 3<>/tmp/work/control.in
$t -S $s -f /dev/null -C attach-session -t =bench: <&3 | sleep 100000 &
n=0
until [ "$($t -S $s -f /dev/null list-clients -F '#{client_control_mode}' | grep -c 1)" = 1 ]; do
    n=$((n + 1)); [ $n -lt 300 ] || { echo 'control client did not attach' >&2; exit 1; }
    sleep 0.01
done
pane=$($t -S $s -f /dev/null display-message -p -t =bench: '#{pane_id}')
echo "refresh-client -A '$pane:pause'" >&3
sleep 0.2
echo "refresh-client -A '$pane:continue'" >&3
sleep 0.2
LOAD
)
    load_start='touch /tmp/work/start.gate'
fi
measure=$(cat <<LOOP
i=0
while [ \$i -lt $count ]; do
    if [ "$delay" = 0 ]; then
        \$t -S \$s -f /dev/null $cli_args >/dev/null
    else
        # Paced runs log each round trip (ns) like the matrix's ping latency.
        b=\$(date +%s%N)
        \$t -S \$s -f /dev/null $cli_args >/dev/null
        echo \$((\$(date +%s%N) - b)) >>/tmp/work/evidence/cli-ns.txt
        sleep $delay
    fi
    i=\$((i + 1))
done
LOOP
)
if [[ $load == throughput ]]; then
    # Same emitter arguments and completion poll as the matrix's throughput_measurement.
    pane_command="'/usr/bin/python3 $emitter emit --bytes 16777216 --chunk-bytes 65536 --interval-seconds 0 --gate /tmp/work/start.gate'"
    # shellcheck disable=SC2016  # $t/$s expand in the generated driver.sh
    load_setup='$t -S $s -f /dev/null set-option -g remain-on-exit on'
    # Each poll also records the CPU the server and the emitter last ran on
    # (field 39 of /proc/PID/stat, read with shell builtins so no extra process
    # runs); comm may hold spaces, so fields are counted after the last ") ".
    measure=$(cat <<'LOOP'
sp=$(cat /tmp/work/evidence/server.nspid)
pp=$($t -S $s -f /dev/null display-message -p -t =bench: '#{pane_pid}')
last_cpu() { l=; read -r l <"/proc/$1/stat" 2>/dev/null || { echo -; return; }; set -- ${l##*) }; eval "echo \${37}"; }
b=$(date +%s%N)
touch /tmp/work/start.gate
until [ "$($t -S $s -f /dev/null list-panes -a -F '#{pane_dead}')" = 1 ]; do
    echo "$(last_cpu $sp) $(last_cpu $pp)" >>/tmp/work/evidence/cpus.txt
    sleep 0.005
done
echo $(($(date +%s%N) - b)) >>/tmp/work/evidence/throughput-ns.txt
LOOP
)
fi
cat >"$run/driver.sh" <<EOF
set -eu
t=/tmp/work/bin/tmux; s=/tmp/work/sockets/bench
\$t -S \$s -f /dev/null new-session -d -s bench -x 80 -y 24 $pane_command
$load_setup
\$t -S \$s -f /dev/null display-message -p -t =bench: '#{pid}' >/tmp/work/evidence/server.nspid
echo \$\$ >/tmp/work/evidence/driver.nspid
read -r go </tmp/work/go.fifo
$load_start
$measure
echo done >/tmp/work/evidence/loop.done
read -r stop </tmp/work/stop.fifo
\$t -S \$s -f /dev/null kill-server
EOF

sandbox_build_bwrap "$run" "$library_path"
bw_pid='' perf_pids=()
cleanup() {
    local status=$?
    for pid in "${perf_pids[@]}"; do sudo -n kill -INT "$pid" 2>/dev/null || true; done
    [[ -n $bw_pid ]] && kill -TERM "$bw_pid" 2>/dev/null || true
    wait 2>/dev/null || true
    for kept in cli-ns.txt throughput-ns.txt cpus.txt; do
        [[ ! -e $run/evidence/$kept ]] || cp -- "$run/evidence/$kept" "$output/"
    done
    log "stage=exit status=$status"
}
trap cleanup EXIT

"${SANDBOX_BWRAP[@]}" --setenv LANG C.UTF-8 --chdir /tmp/work -- /bin/sh /tmp/work/driver.sh \
    >"$output/driver.stdout" 2>"$output/driver.stderr" &
bw_pid=$!

host_pid_for() {  # map a namespaced pid inside this bwrap tree to its host pid
    local want=$1 pid
    for status in /proc/[0-9]*/status; do
        pid=${status#/proc/}; pid=${pid%/status}
        read -r _ ns < <(awk '/^NSpid:/{print $2, $NF}' "$status" 2>/dev/null) || continue
        [[ ${ns:-} == "$want" ]] || continue
        # Must descend from our bwrap.
        local p=$pid
        while [[ $p -gt 1 ]]; do
            [[ $p == "$bw_pid" ]] && { echo "$pid"; return 0; }
            # comm may contain spaces ("tmux: server"); ppid is the 2nd field after ") ".
            p=$(sed 's/.*) //' "/proc/$p/stat" 2>/dev/null | cut -d' ' -f2)
            [[ $p =~ ^[0-9]+$ ]] || p=1
        done
    done
    return 1
}

for _ in $(seq 100); do
    [[ -s $run/evidence/driver.nspid && -s $run/evidence/server.nspid ]] && break
    sleep 0.05
done
driver_host=$(host_pid_for "$(cat "$run/evidence/driver.nspid")")
server_host=$(host_pid_for "$(cat "$run/evidence/server.nspid")")
log "stage=ready driver_host=$driver_host server_host=$server_host"

start_perf() {  # role pid
    local role=$1 pid=$2 ctl="$output/$1.ctl" ack="$output/$1.ack"
    mkfifo "$ctl" "$ack"
    if [[ $mode == stat ]]; then
        sudo -n "$PERF" stat -D -1 --control "fifo:$ctl,$ack" \
            -e task-clock,cycles,instructions,context-switches,cpu-migrations,page-faults \
            -p "$pid" -o "$output/$role.stat" &
    elif [[ $mode == split ]]; then
        # Instructions and cycles split by privilege level, four counters so nothing multiplexes: tells whether a
        # difference in `stat` is the role's own code or the kernel work it asks for.
        sudo -n "$PERF" stat -D -1 --control "fifo:$ctl,$ack" \
            -e instructions:u,instructions:k,cycles:u,cycles:k \
            -p "$pid" -o "$output/$role.stat" &
    elif [[ $mode == sys ]]; then
        sudo -n "$PERF" stat -D -1 --control "fifo:$ctl,$ack" -e 'raw_syscalls:sys_enter' \
            -e 'syscalls:sys_enter_recvmsg,syscalls:sys_enter_sendmsg,syscalls:sys_enter_epoll_wait' \
            -e 'syscalls:sys_enter_poll,syscalls:sys_enter_epoll_ctl,syscalls:sys_enter_read' \
            -e 'syscalls:sys_enter_write,syscalls:sys_enter_mmap,syscalls:sys_enter_munmap' \
            -e 'syscalls:sys_enter_rt_sigaction,syscalls:sys_enter_rt_sigprocmask,syscalls:sys_enter_brk' \
            -e 'syscalls:sys_enter_socketpair,syscalls:sys_enter_fcntl,syscalls:sys_enter_close' \
            -e 'syscalls:sys_enter_eventfd2,syscalls:sys_enter_epoll_create1,syscalls:sys_enter_futex' \
            -p "$pid" -o "$output/$role.stat" &
    elif [[ $mode == wake ]]; then
        # Every 8-byte write (eventfd wakeups) with a DWARF call graph.
        sudo -n "$PERF" record -D -1 --control "fifo:$ctl,$ack" -e syscalls:sys_enter_write \
            --filter 'count == 8' -c 1 -g --call-graph dwarf,16384 \
            -p "$pid" -o "$output/$role.perf.data" 2>"$output/$role.record.stderr" &
    elif [[ $mode == insn ]]; then
        # Every 400009th user instruction with a frame-pointer call graph (profiling builds keep frame pointers):
        # attributes work rather than time, so two builds' instruction counts compare function by function. The
        # period keeps a ~8 G instructions/s server under a 31000/s kernel.perf_event_max_sample_rate; a shorter one
        # is throttled and silently loses samples (`perf report --stats` shows THROTTLE events).
        sudo -n "$PERF" record -D -1 --control "fifo:$ctl,$ack" -e instructions:u -c 400009 -g --call-graph fp \
            -p "$pid" -o "$output/$role.perf.data" 2>"$output/$role.record.stderr" &
    elif [[ $mode == cycles ]]; then
        # Every 100003rd user cycle, same call graph as insn: equal instruction counts can still cost different cycles
        # (atomics, cache and branch misses), and this shows where. ~1.2 G cycles/s stays under the sample-rate limit.
        sudo -n "$PERF" record -D -1 --control "fifo:$ctl,$ack" -e cycles:u -c 100003 -g --call-graph fp \
            -p "$pid" -o "$output/$role.perf.data" 2>"$output/$role.record.stderr" &
    elif [[ $mode == faults ]]; then
        # Every user page fault with its data address, to attribute faults to mappings.
        sudo -n "$PERF" record -D -1 --control "fifo:$ctl,$ack" -e page-faults -c 1 -d \
            -p "$pid" -o "$output/$role.perf.data" 2>"$output/$role.record.stderr" &
    else
        sudo -n "$PERF" record -D -1 --control "fifo:$ctl,$ack" -F 4999 -g --call-graph dwarf,32768 \
            -p "$pid" -o "$output/$role.perf.data" 2>"$output/$role.record.stderr" &
    fi
    perf_pids+=($!)
    exec {fd}<>"$ctl"; eval "ctl_$role=$fd"
    exec {fd}<>"$ack"; eval "ack_$role=$fd"
}
perf_cmd() {  # role command
    local ctl ack reply
    eval "ctl=\$ctl_$1; ack=\$ack_$1"
    printf '%s\n' "$2" >&"$ctl"
    IFS= read -r -t 10 reply <&"$ack" || { log "ERROR no ack role=$1 cmd=$2"; return 1; }
    log "perf role=$1 cmd=$2 ack=$reply"
}

if [[ $mode == bt ]]; then
    # BT_PROG is a bpftrace program whose $1 is the server host pid and $2 the
    # sandbox pid-namespace inode. It runs from attach to the end of the loop;
    # setup finished before attach.
    [[ -n ${BT_PROG:-} ]] || { log "ERROR BT_PROG unset"; exit 2; }
    pidns=$(stat -L -c %i "/proc/$server_host/ns/pid")
    # shellcheck disable=SC2024  # the output file is meant to stay user-owned
    sudo -n bpftrace -e "$BT_PROG" "$server_host" "$pidns" >"$output/server.bt" 2>"$output/server.bt.stderr" &
    perf_pids+=($!)
    attached() { grep -qE '^Attach(ed|ing) ' "$output/server.bt" "$output/server.bt.stderr" 2>/dev/null; }
    for _ in $(seq 400); do attached && break; sleep 0.05; done
    attached || { log "ERROR bpftrace did not attach"; exit 1; }
    sleep 0.3
    log "stage=bt-attached"
    echo go >"$run/go.fifo"
    for _ in $(seq 2400); do [[ -e $run/evidence/loop.done ]] && break; sleep 0.025; done
    [[ -e $run/evidence/loop.done ]] || { log "ERROR loop did not finish"; exit 1; }
    for pid in "${perf_pids[@]}"; do sudo -n pkill -INT -P "$pid" 2>/dev/null || true; done
    for pid in "${perf_pids[@]}"; do wait "$pid" || true; done
    perf_pids=()
    echo stop >"$run/stop.fifo"
    wait "$bw_pid" || true
    bw_pid=''
    log "stage=complete"
    exit 0
fi

start_perf clients "$driver_host"
start_perf server "$server_host"
sleep 1  # perf attaches before it reads the control fifo; the ack below proves it.
perf_cmd clients enable
perf_cmd server enable
started=$(date +%s%N)
echo go >"$run/go.fifo"
for _ in $(seq 2400); do [[ -e $run/evidence/loop.done ]] && break; sleep 0.025; done
[[ -e $run/evidence/loop.done ]] || { log "ERROR loop did not finish"; exit 1; }
finished=$(date +%s%N)
perf_cmd clients disable
perf_cmd server disable
log "stage=window wall_ns=$((finished - started)) per_op_us=$(( (finished - started) / count / 1000 ))"
for pid in "${perf_pids[@]}"; do sudo -n kill -INT "$pid" 2>/dev/null || true; done
for pid in "${perf_pids[@]}"; do wait "$pid" || true; done
perf_pids=()
echo stop >"$run/stop.fifo"
wait "$bw_pid" || true
bw_pid=''
sudo -n chown -R "$(id -u):$(id -g)" "$output" 2>/dev/null || true
log "stage=complete"
