using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals;
using Antmicro.Renode.Time;
using System.Collections.Generic;
using System.Globalization;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public sealed class Db4bEcho : IPeripheral, IGPIOReceiver
    {
        public Db4bEcho(IMachine machine)
        {
            this.machine = machine;
            Rx = new GPIO();
            Capture = new GPIO();
            StoreDip = new GPIO();
            Dilation = 1;
            Reset();
        }

        public GPIO Rx { get; }
        public GPIO Capture { get; }
        public double FilterMicroseconds { get; set; }
        public GPIO StoreDip { get; }
        public bool DipStoreAfterBreak { get; set; }
        public double StoreDipMicroseconds { get; set; }
        public double StoreRestoreMicroseconds { get; set; }
        public bool DipStore
        {
            get => StoreDip.IsSet;
            set => StoreDip.Set(value);
        }
        public uint Transitions { get; private set; }
        public bool InjectCollision { get; set; }
        public double CollisionStartMicroseconds { get; set; } = 624;
        public double Dilation { get; set; }
        public double EchoDelayMicroseconds { get; set; }
        public uint EchoesUsed { get; private set; }

        public void QueueDelay(double delay)
        {
            measured.Enqueue(delay);
        }

        public void ScheduleRx(double at, bool high)
        {
            After(System.Math.Max(0, at - FilterMicroseconds), () => Rx.Set(high));
            After(at, () => Capture.Set(high));
        }

        public bool Peer
        {
            get => peer;
            set
            {
                peer = value;
                Propagate();
            }
        }

        public void OnGPIO(int number, bool value)
        {
            if(drive != value)
            {
                ++Transitions;
                System.Console.WriteLine("EDGE " + machine.ElapsedVirtualTime.TimeElapsed.TotalSeconds.ToString("R", CultureInfo.InvariantCulture) + " " + value);
                if(value)
                {
                    driveSince = machine.ElapsedVirtualTime.TimeElapsed;
                }
                else if(BusMicroseconds(machine.ElapsedVirtualTime.TimeElapsed - driveSince) >= BreakMinimumMicroseconds)
                {
                    AfterBreak();
                }
                if(value && InjectCollision)
                {
                    InjectCollision = false;
                    machine.ScheduleAction(BusInterval(CollisionStartMicroseconds), _ => Peer = true);
                    machine.ScheduleAction(BusInterval(CollisionStartMicroseconds + CollisionMicroseconds), _ => Peer = false);
                }
                drive = value;
                Propagate();
            }
        }

        public void Reset()
        {
            drive = false;
            peer = false;
            Transitions = 0;
            EchoesUsed = 0;
            measured.Clear();
            Rx.Set(true);
            Capture.Set(true);
            StoreDip.Set(false);
        }

        public void QueueForeignFrame(uint data, int bits, double halfMicroseconds, double afterBreakMicroseconds)
        {
            foreign.Add(() => machine.ScheduleAction(BusInterval(afterBreakMicroseconds), _ => PlayFrame(data, bits, halfMicroseconds)));
        }

        public void PlayFrame(uint data, int bits, double halfMicroseconds)
        {
            var at = 0.0;
            for(var bit = bits; bit >= 0; --bit)
            {
                var low = bit == bits || ((data >> bit) & 1) == 1;
                SchedulePeer(at, low);
                SchedulePeer(at + halfMicroseconds, !low);
                at += 2 * halfMicroseconds;
            }
            SchedulePeer(at, false);
        }

        private void AfterBreak()
        {
            if(DipStoreAfterBreak)
            {
                DipStoreAfterBreak = false;
                machine.ScheduleAction(BusInterval(StoreDipMicroseconds), _ => DipStore = true);
                machine.ScheduleAction(BusInterval(StoreRestoreMicroseconds), _ => DipStore = false);
            }
            foreach(var play in foreign)
            {
                play();
            }
            foreign.Clear();
        }

        private void SchedulePeer(double microseconds, bool value)
        {
            machine.ScheduleAction(BusInterval(microseconds), _ => Peer = value);
        }

        private double BusMicroseconds(TimeInterval interval)
        {
            return interval.TotalSeconds * MicrosecondsPerSecond * Dilation;
        }

        private TimeInterval BusInterval(double microseconds)
        {
            return TimeInterval.FromSeconds(microseconds / MicrosecondsPerSecond / Dilation);
        }

        private void Propagate()
        {
            var level = !(drive || peer);
            if(Transitions > EchoesUsed && measured.Count > 0)
            {
                ++EchoesUsed;
                ScheduleRx(measured.Dequeue(), level);
                return;
            }
            ScheduleRx(EchoDelayMicroseconds, level);
        }

        private void After(double microseconds, System.Action action)
        {
            if(microseconds <= 0)
            {
                action();
                return;
            }
            machine.ScheduleAction(BusInterval(microseconds), _ => action());
        }

        private const double CollisionMicroseconds = 416;
        private const double BreakMinimumMicroseconds = 1000;
        private const double MicrosecondsPerSecond = 1e6;
        private readonly IMachine machine;
        private readonly Queue<double> measured = new Queue<double>();
        private bool drive, peer;
        private TimeInterval driveSince;
        private readonly List<System.Action> foreign = new List<System.Action>();
    }
}
