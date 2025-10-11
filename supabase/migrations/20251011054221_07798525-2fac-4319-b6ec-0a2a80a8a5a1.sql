-- Enable RLS on rsvp table (existing table that needs RLS)
ALTER TABLE public.rsvp ENABLE ROW LEVEL SECURITY;

-- Allow everyone to view and insert RSVP entries
CREATE POLICY "Anyone can view RSVP entries"
ON public.rsvp
FOR SELECT
USING (true);

CREATE POLICY "Anyone can insert RSVP entries"
ON public.rsvp
FOR INSERT
WITH CHECK (true);