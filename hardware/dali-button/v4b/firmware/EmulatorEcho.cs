using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals;
using Antmicro.Renode.Time;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public sealed class Db4bEcho : IPeripheral, IGPIOReceiver
    {
        public Db4bEcho(IMachine machine)
        {
            this.machine = machine;
            Rx = new GPIO();
            Reset();
        }

        public GPIO Rx { get; }
        public uint Transitions { get; private set; }
        public bool InjectCollision { get; set; }
        public bool Peer
        {
            get => peer;
            set
            {
                peer = value;
                Rx.Set(!(drive || peer));
            }
        }

        public void OnGPIO(int number, bool value)
        {
            if(drive != value)
            {
                ++Transitions;
                System.Console.WriteLine("EDGE " + machine.ElapsedVirtualTime.TimeElapsed + " " + value);
                if(value && InjectCollision)
                {
                    InjectCollision = false;
                    machine.ScheduleAction(TimeInterval.FromMicroseconds(624), _ => Peer = true);
                    machine.ScheduleAction(TimeInterval.FromMicroseconds(1040), _ => Peer = false);
                }
                drive = value;
                Rx.Set(!(drive || peer));
            }
        }

        public void Reset()
        {
            drive = false;
            peer = false;
            Transitions = 0;
            Rx.Set(true);
        }

        private readonly IMachine machine;
        private bool drive, peer;
    }
}
