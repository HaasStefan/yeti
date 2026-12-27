export function Receipt({ item, cents }) {
  return <p>{item}: {(cents / 100).toFixed(2)}</p>
}
