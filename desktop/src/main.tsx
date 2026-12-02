import { createRoot } from 'react-dom/client'
import { MotionConfig } from 'framer-motion'
import { App } from './app/App'
import './styles.css'

createRoot(document.getElementById('root')!).render(<MotionConfig reducedMotion="user"><App/></MotionConfig>)
