// Example plugin node handler.
// Runs in the FlowForge script subprocess: `input` is the node input value and
// the returned value becomes the node's `output` envelope.
const name = input && input.name ? input.name : 'world';
return { greeting: `Hello ${name}`, plugin: 'example-tools' };
