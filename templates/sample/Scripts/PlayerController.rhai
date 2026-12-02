// Roll with WASD or the arrow keys. Space jumps.
let speed = 8.0;
let jump = 5.0;
let grounded = false;

fn Update() {
    if Input.GetKeyDown("space") && this.grounded {
        rigidbody.AddImpulse(Vector3.up * this.jump);
        this.grounded = false;
    }
    // Fell off the edge? Start again.
    if transform.position.y < -10 {
        transform.position = Vector3(0, 2, 0);
        rigidbody.velocity = Vector3.zero;
    }
}

fn FixedUpdate() {
    let move_dir = Vector3(Input.GetAxis("Horizontal"), 0, Input.GetAxis("Vertical"));
    rigidbody.AddForce(move_dir * this.speed);
}

fn OnCollisionEnter(other) {
    this.grounded = true;
}
