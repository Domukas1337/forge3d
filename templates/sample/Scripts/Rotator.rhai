// Spins the object. Change the speed in the Inspector.
let speed = Vector3(0, 60, 0);

fn Update() {
    transform.Rotate(this.speed * Time.deltaTime);
}
