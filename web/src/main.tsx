import '@fontsource-variable/familjen-grotesk'
import './style.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter, Link, NavLink, Route, Routes } from 'react-router'
import { Companies } from './Companies'
import { CompanyPage } from './Company'
import { Checks } from './Checks'
import { Rules } from './Rules'

function App() {
  return (
    <>
      <header className="bar">
        <Link to="/" className="brand">
          <img src="/mark.svg" alt="" width="28" height="28" />
          nordfilings
        </Link>
        <nav>
          <NavLink to="/" end>
            Companies
          </NavLink>
          <NavLink to="/checks">Checks</NavLink>
          <NavLink to="/rules">Rules</NavLink>
        </nav>
      </header>
      <main>
        <Routes>
          <Route path="/" element={<Companies />} />
          <Route path="/companies/:id" element={<CompanyPage />} />
          <Route path="/checks" element={<Checks />} />
          <Route path="/rules" element={<Rules />} />
          <Route path="*" element={<p>There is no page here. Go back to the <Link to="/">companies</Link>.</p>} />
        </Routes>
      </main>
      <footer>
        Built from public filings on <a href="https://filings.xbrl.org">filings.xbrl.org</a>, from{' '}
        <a href="https://bolagsverket.se">Bolagsverket</a>, and in the{' '}
        <a href="https://www.brreg.no">Brønnøysund registers</a>, which publish under the{' '}
        <a href="https://data.norge.no/nlod/no">Norwegian Licence for Open Government Data</a>. For research and education. Not investment advice, and not suitable for regulatory reporting.
      </footer>
    </>
  )
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <BrowserRouter>
      <App />
    </BrowserRouter>
  </StrictMode>,
)
