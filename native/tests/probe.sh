w=$(mktemp -d); export XDG_RUNTIME_DIR=$w/run XDG_DATA_HOME=$w LANG=en_US.UTF-8; mkdir -m 700 $w/run
ffmpeg -v error -f lavfi -i "aevalsrc=0.2*sin(2*PI*300*t)+0.2*sin(2*PI*5000*t):s=48000:d=900" -ac 2 $w/tones.wav
ls -l $w; file $w/tones.wav; df -h /tmp | tail -1
pulseaudio --daemonize --exit-idle-time=-1 --log-target=newfile:$w/pulse.log -v
sleep 2
pactl load-module module-null-sink sink_name=speakers
pactl set-default-sink speakers
paplay -v $w/tones.wav & p=$!
sleep 3
pactl list short sinks; pactl list short sources; pactl list short sink-inputs; jobs
timeout 1.8 parec --device=speakers.monitor --latency-msec=20 --format=s16le --rate=48000 --channels=2 > $w/a.raw; echo $?
parec -v --device=speakers.monitor --latency-msec=20 --format=s16le --rate=48000 --channels=2 > $w/b.raw & q=$!; sleep 2; kill $q
timeout 1.8 parec -d speakers.monitor > $w/c.raw
ls -l $w
ffmpeg -v error -y -f s16le -ar 48000 -ac 2 -i $w/b.raw $w/b.wav; ls -l $w/b.wav
ffmpeg -hide_banner -i $w/b.wav -af "bandpass=f=300:width_type=q:w=5,atrim=start=0.3,volumedetect" -f null - < /dev/null
kill $p; tail -40 $w/pulse.log
