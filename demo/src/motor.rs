// Demonstration only. No hardware access.
pub fn motor_control(target_speed: i32, measured: i32) -> u16 {
    let error = target_speed - measured;
    let output = proportional(error);
    clamp_duty(output)
}

fn proportional(error: i32) -> i32 {
    error * 2
}

fn clamp_duty(output: i32) -> u16 {
    output.clamp(0, 1000) as u16
}
