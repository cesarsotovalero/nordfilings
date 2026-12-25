import { type Mapping, useApi } from './api'

export function Rules() {
  const { data, error } = useApi<Mapping>('/mapping')
  if (error) return <p role="alert">{error}</p>
  if (!data) return <p>Loading the rules.</p>
  const label = (id: string) => data.items.find((i) => i.id === id)?.label ?? id
  return (
    <>
      <h1>How filed tags become one set of statements</h1>
      <p>
        Companies tag the same idea in different ways. For each line, the first tag in the list that a report uses wins.
        If a required input is missing, the line stays empty rather than being guessed. A star stands for the tags that
        companies define themselves. These are the rules in version {data.version}.
      </p>
      <div className="scroll">
        <table className="rules">
          <thead>
            <tr>
              <th scope="col">Line</th>
              <th scope="col">Read from</th>
            </tr>
          </thead>
          <tbody>
            {data.items.map((i) => (
              <tr key={i.id}>
                <th scope="row">
                  {i.label}
                  {i.note && <small>{i.note}</small>}
                </th>
                <td>
                  {i.concepts.map((c) => (
                    <div key={c.name}>
                      <span className="concept">{c.name}</span>
                      {c.note && <small>{c.note}</small>}
                    </div>
                  ))}
                  {i.formula.length > 0 && (
                    <div>
                      {i.concepts.length > 0 && 'Otherwise '}
                      {i.formula.map((t, n) => (
                        <span key={t.item}>
                          {Number(t.weight) < 0 ? ' − ' : n > 0 ? ' + ' : ''}
                          {label(t.item)}
                          {t.optional && ' (if reported)'}
                        </span>
                      ))}
                    </div>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  )
}
