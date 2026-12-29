if (-not ('OwnerChecks.QuickButton' -as [type])) {
    Add-Type -ReferencedAssemblies System.Windows.Forms, System.Windows.Forms.Primitives, System.Drawing.Primitives, System.ComponentModel.Primitives -TypeDefinition @"
using System;
using System.Windows.Forms;

namespace OwnerChecks
{
    public sealed class QuickButton : Button
    {
        private const int WM_MOUSEACTIVATE = 0x0021;
        private const int MA_NOACTIVATE = 3;

        public QuickButton()
        {
            SetStyle(ControlStyles.Selectable, false);
            TabStop = false;
        }

        protected override void WndProc(ref Message message)
        {
            if (message.Msg == WM_MOUSEACTIVATE)
            {
                message.Result = (IntPtr)MA_NOACTIVATE;
                return;
            }
            base.WndProc(ref message);
        }
    }
}
"@
}
