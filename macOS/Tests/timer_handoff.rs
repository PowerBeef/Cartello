// Included only in the disposable nemu64-test build, immediately after CountHazards.
// All five upstream tests and their timed assembly remain unchanged.
pub struct TimerHandoff;

impl Test for TimerHandoff {
    fn name(&self) -> &str {
        "Count wrap, simultaneous IP7 and IP0, Compare acknowledgement"
    }

    fn level(&self) -> Level {
        Level::COP0Hazard
    }

    fn values(&self) -> Vec<Box<dyn Any>> {
        Vec::new()
    }

    fn run(&self, _value: &Box<dyn Any>) -> Result<(), String> {
        use crate::cop0::{cause, compare, set_compare};

        // The boot code explicitly writes zero. CountHazards restores Count
        // after wrapping it. That transfer cannot acknowledge the timer.
        let original = compare();
        let pending = cause().interrupt_compare();
        let previous = status();
        let result = if pending {
            // IP7 is masked. Require the complete Cause (0x8100), vector,
            // status and exact EPC for a software interrupt with IP7 pending.
            test_sw_interrupt(
                previous.with_interrupt_mask_sw1(true).with_ie(true),
                Cause::DEFAULT.with_interrupt_sw1(true).with_interrupt_compare(true),
                previous,
                0,
                true,
            )
        } else {
            Ok(())
        };
        let still_pending = cause().interrupt_compare();
        // Run cleanup even on a failed check so later cases are independent.
        set_compare(original);
        unsafe { asm!("nop", "nop", "nop") };
        soft_assert_eq(original, 0, "Boot Compare")?;
        soft_assert_eq(pending, true, "IP7 missing after Count wrap and restore")?;
        result?;
        soft_assert_eq(still_pending, true, "Cause write cleared IP7")?;
        soft_assert_eq(cause().interrupt_compare(), false, "Compare did not clear IP7")?;
        soft_assert_eq(compare(), original, "Compare value changed")?;
        Ok(())
    }
}
