import { Routes, Route, Link } from 'react-router-dom'
import Landing from './pages/Landing'
import Dashboard from './pages/Dashboard'
import SampleDataBanner from './components/SampleDataBanner'

function App() {
  return (
    <>
      <SampleDataBanner />
      <Routes>
      <Route path="/" element={<Landing />} />
      <Route path="/dashboard" element={<Dashboard />} />
      <Route path="*" element={<main className="mx-auto max-w-xl p-8">
        <h1 className="mb-3 text-2xl font-bold">Page not found</h1>
        <Link to="/dashboard">Open the workbench</Link>
      </main>} />
      </Routes>
    </>
  )
}

export default App
