using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals;
using Antmicro.Renode.Time;
using System.Globalization;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public sealed class Db4bEcho : IPeripheral, IGPIOReceiver
    {
        public Db4bEcho(IMachine machine)
        {
            this.machine = machine;
            Rx = new GPIO();
            Dilation = 1;
            Reset();
        }

        public GPIO Rx { get; }
        public uint Transitions { get; private set; }
        public bool InjectCollision { get; set; }
        public double Dilation { get; set; }
        public double EchoDelayMicroseconds { get; set; }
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
                if(value && InjectCollision)
                {
                    InjectCollision = false;
                    machine.ScheduleAction(BusInterval(CollisionStartMicroseconds), _ => Peer = true);
                    machine.ScheduleAction(BusInterval(CollisionEndMicroseconds), _ => Peer = false);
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
            Rx.Set(true);
        }

        private TimeInterval BusInterval(double microseconds)
        {
            return TimeInterval.FromSeconds(microseconds / MicrosecondsPerSecond / Dilation);
        }

        private void Propagate()
        {
            var level = !(drive || peer);
            if(EchoDelayMicroseconds <= 0)
            {
                Rx.Set(level);
                return;
            }
            machine.ScheduleAction(BusInterval(EchoDelayMicroseconds), _ => Rx.Set(level));
        }

        private const double CollisionStartMicroseconds = 624;
        private const double CollisionEndMicroseconds = 1040;
        private const double MicrosecondsPerSecond = 1e6;
        private readonly IMachine machine;
        private bool drive, peer;
    }
}
